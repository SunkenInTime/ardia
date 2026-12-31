import { spawn, spawnSync } from "node:child_process";
import * as fs from "node:fs";
import { appendFileSync, existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync } from "node:fs";
import { availableParallelism, cpus, tmpdir } from "node:os";
import { join, posix } from "node:path";
import { fileURLToPath } from "node:url";
import { scansPath as pipefailLintScans } from "../../tools/checks/lint-pipefail-readers.mjs";

const SKIP_REPORTER = new URL("./skip-reporter.mjs", import.meta.url).href;
const FAILURE_REPORTER = new URL("./failure-reporter.mjs", import.meta.url).href;
const TEST_PROGRESS = new URL("./root-test-progress.mjs", import.meta.url).href;
const TEST_PART = new URL("./root-test-part.mjs", import.meta.url).href;
const KNOWN_ISSUES = new URL("./known-issues.json", import.meta.url);
const NEEDS_A_MAC = /\b(?:macos|mac|appkit|mach-o|plutil|plistbuddy|lipo|codesign|bsd stat)\b|\/applications\b/i;
const NEEDS_LINUX = /^needs Linux\b/;
const RUN_BY_ANOTHER_WORKFLOW = [
  /^needs [\w, -]+ \(the Linux workflow installs them\)$/,
  /^runs only as root$/,
  /^root never hands over$/,
  /^requires cargo, rustc, git, tar, zstd and python3$/,
  /^needs the history back to [0-9a-f]+ \(fetch-depth: 0\)$/,
  /^needs clang with its profile runtime and llvm-profdata$/,
  /^needs Clang and llvm-profdata$/,
  /^needs lsof and (?:flock|lockf|a user who can be refused)$/,
  /^needs origin\/main$/,
  / is a fallback the helper always searches$/,
];
const RUN_BY_HAND = /\bARDIA_TEST_REAL_\w+/;
const COMPARES_WITH_MAC = /process\.platform\s*[!=]==\s*"darwin"/;
const SAME_ON_LINUX = new Set([
  "scripts/ci/promises.test.mjs",
  "scripts/ci/workflow-paths.test.mjs",
  "scripts/build/linux/release-assets.test.mjs",
  "tools/checks/invariants.test.mjs",
]);
const MAC_WORKFLOW = ".github/workflows/_os-macos.yml";
const MAC_SOURCE_PATTERN = /^(?:scripts|tools\/checks|engine|\.agents\/skills)\/(?!.*\.(?:md|json|tsv|patch)$)/s;
const RUN_BY_NO_JOB_YET = [
  /^no v\* tags in this clone$/,
  /^needs cargo and this workspace's dependencies already fetched$/,
  /^pnpm isn't installed$/,
  /^needs lld-link$/,
  /^the Expo app is gone$/,
  /with cargo and a filled registry cache$/,
];
const FULL_RUN_SHARDS = [1, 2, 3, 4];
const SHARD_SECONDS = 30;
const SHARD_WORKERS = 8;
const FILE_TIMEOUT_MS = 6 * 60_000;
const SHARD_ONE_BASE_PENALTY = 12;
const SHARD_ONE_DOCS_PENALTY = 36;
const SHARD_ONE_PIN_PENALTY = 28;

const HEAVY_SECONDS = {
  "scripts/perf/desktop/rival-stop.test.mjs": 169,
  "scripts/dev/agent/run.test.mjs": 91,
  "scripts/release/signed-carryover.test.mjs": 82,
  "scripts/ci/workflow-paths.test.mjs": 77,
  "scripts/build/linux/crash-report-test.test.mjs": 75,
  "scripts/build/linux/smoke-wayland-input.test.mjs": 44,
  "scripts/build/linux/smoke-wayland.test.mjs": 41,
  "scripts/check.test.mjs": 37,
  "scripts/dev/agent/kill-while-deleting.test.mjs": 29,
  "scripts/release/appcast.test.mjs": 26,
  "scripts/release/publish.test.mjs": 26,
  "engine/scripts/fetch-ci-engine.test.mjs": 22,
  "engine/engine-key.test.mjs": 20,
  "scripts/ci/linux-fixture-scope.test.mjs": 18,
  "tools/checks/invariants.test.mjs": 18,
  "scripts/build/linux/smoke.test.mjs": 18,
  "engine/tests/ubo-ad-shield.test.mjs": 17,
  "scripts/find-replace-page.test.mjs": 17,
  "scripts/build/linux/smoke-record.test.mjs": 17,
  "scripts/release/preflight.test.mjs": 17,
  "tools/checks/security/boundaries.test.mjs": 16,
  "scripts/dev/agent/warm-main.test.mjs": 16,
  "scripts/ci/workflow-embeds.test.mjs": 16,
  "scripts/build/linux/drm-check.test.mjs": 13,
  "scripts/dev/agent/film-android.test.mjs": 12,
  "scripts/ci/select-root-tests.test.mjs": 12,
  "scripts/release/smoke-harness.test.mjs": 12,
  "scripts/perf/desktop/processes.test.mjs": 11,
  "scripts/lib/cargo-path.test.mjs": 11,
  "engine/tests/ubo-dom-watcher.test.mjs": 10,
  "engine/tests/ubo-hiding-cleanup.test.mjs": 10,
  "scripts/dev/agent/run-download.test.mjs": 10,
  "scripts/build/macos-engine-fallback.test.mjs": 9,
  "scripts/lib/worktree-deps.test.mjs": 9,
  "scripts/build/linux/release-assets.test.mjs": 9,
  "scripts/release/official-plugins.test.mjs": 9,
  "scripts/dev/test-lab/test-lab.test.mjs": 9,
  "scripts/dev/agent/ci-status-runs.test.mjs": 8,
  "scripts/dev/agent/deadline.test.mjs": 8,
  "scripts/dev/agent/guard-git.test.mjs": 8,
  "scripts/dev/agent/locked.test.mjs": 8,
  "engine/tests/mac-crash-guards-wiring.test.mjs": 7,
  "scripts/dev/agent/disk-guard.test.mjs": 7,
  "tools/checks/lint-render-reach.test.mjs": 7,
  "scripts/release/artifact-entry-fetch.test.mjs": 7,
  "engine/tests/engine-match.test.mjs": 6,
  "scripts/dev/agent/ci-status.test.mjs": 6,
  "scripts/dev/agent/film-flow-windows.test.mjs": 6,
  "scripts/dev/agent/film-gnome.test.mjs": 6,
  "scripts/dev/agent/run-revert.test.mjs": 6,
  "scripts/dev/symbolicate-crash.test.mjs": 6,
  "scripts/dev/verify-packaged-features.test.mjs": 6,
  "engine/tests/ubo-my-filters.test.mjs": 5,
  "scripts/dev/agent/guard-kill.test.mjs": 5,
  "scripts/dev/agent/land.test.mjs": 5,
  "scripts/dev/agent/pick-host.test.mjs": 5,
  "scripts/build/linux/smoke-logout.test.mjs": 5,
  "scripts/release/update-tap.test.mjs": 5,
  "engine/tests/fullscreen-own-capture-wiring.test.mjs": 4,
  "scripts/dev/agent/ci-status-heads.test.mjs": 4,
  "scripts/check-touched.test.mjs": 4,
  "scripts/release/intel-workflow.test.mjs": 4,
  "scripts/release/nightly.test.mjs": 4,
  "scripts/release/site-version.test.mjs": 4,
  "engine/tests/ubo-compiled-lists.test.mjs": 3,
  "scripts/dev/agent/ci-status-limits.test.mjs": 3,
  "scripts/dev/agent/engine-build.test.mjs": 3,
  "scripts/dev/agent/fetch-ci.test.mjs": 3,
  "scripts/dev/agent/film-flow.test.mjs": 3,
  "scripts/perf/desktop/bench-sweep.test.mjs": 3,
  "scripts/ci/kani.test.mjs": 3,
  "engine/scripts/upstream-pins.test.mjs": 3,
  "scripts/build/linux/ardia-launch.test.mjs": 3,
  "scripts/build/linux/browser-slot.test.mjs": 3,
  "scripts/build/linux/location-check.test.mjs": 3,
  "scripts/mobile/build-android-core.test.mjs": 3,
  "scripts/release/saved-login.test.mjs": 3,
  "scripts/release/windows-feeds.test.mjs": 3,
};

const TEST_PARTS = {
  "scripts/perf/desktop/rival-stop.test.mjs": 6,
  "scripts/dev/agent/run.test.mjs": 6,
  "scripts/ci/workflow-paths.test.mjs": 3,
  "scripts/check.test.mjs": 2,
  "scripts/build/linux/crash-report-test.test.mjs": 3,
  "scripts/build/linux/smoke-wayland-input.test.mjs": 2,
  "scripts/build/linux/smoke-wayland.test.mjs": 2,
  "scripts/release/appcast.test.mjs": 2,
  "scripts/release/publish.test.mjs": 2,
  "scripts/release/signed-carryover.test.mjs": 3,
};

const MAC_SECONDS = {
  "scripts/dev/agent/run.test.mjs": 203,
  "scripts/perf/desktop/rival-stop.test.mjs": 180,
  "scripts/release/macos-smoke.test.mjs": 104,
  "scripts/perf/desktop/stable-gate.test.mjs": 54,
  "scripts/dev/agent/remote-check.test.mjs": 53,
  "scripts/build/macos.test.mjs": 43,
  "scripts/dev/agent/warm-main.test.mjs": 38,
  "scripts/release/appcast.test.mjs": 33,
  "engine/tests/mac-known-screens-off-main.test.mjs": 27,
  "scripts/dev/test-lab/test-lab.test.mjs": 22,
  "scripts/lib/worktree-deps.test.mjs": 21,
  "engine/tests/mac-mouse-move-cursor.test.mjs": 19,
  "scripts/native-popover.test.mjs": 18,
  "scripts/perf/desktop/quick-gate.test.mjs": 18,
  "scripts/dev/symbolicate-crash.test.mjs": 16,
  "scripts/release/smoke-harness.test.mjs": 15,
  "scripts/build/dev-hot.test.mjs": 14,
  "scripts/dev/agent/locked.test.mjs": 13,
  "scripts/release/archive.test.mjs": 12,
  "scripts/lib/cargo-path.test.mjs": 11,
  "scripts/perf/desktop/acmark.test.mjs": 11,
  "engine/tests/engine-match.test.mjs": 9,
};
const MAC_PARTS = {
  ...TEST_PARTS,
  "scripts/release/macos-smoke.test.mjs": 4,
  "scripts/perf/desktop/stable-gate.test.mjs": 2,
  "scripts/dev/agent/remote-check.test.mjs": 2,
  "scripts/build/macos.test.mjs": 2,
};
const MAC_FILE_SECONDS = 3;

const FULL_RUN_FILES = new Set([
  "package.json",
  "pnpm-lock.yaml",
  "pnpm-workspace.yaml",
  ".nvmrc",
  ".github/workflows/ci.yml",
]);

const TEST_FILE_PATTERN = /\.test\.[cm]?[jt]sx?$|(?:-test\.mjs|Tests\.swift|Test\.kt)$|(?:^|\/)test_[^/]+\.py$/;
const GPUI_CORE_PATTERN = /^(?:crates|third_party\/gpui)\//;
const GPUI_MANIFEST_FILES = new Set(["Cargo.toml", "Cargo.lock", "clippy.toml", "rust-toolchain.toml", "version.env"]);
const WORKFLOW_PATHS_CRATE_TRIGGER = /(?:^|\/)Cargo\.toml$|\/(?:icons|resources)\/|\.icns$/;
const CARGO_PATH_CONSUMERS = new Set([
  "scripts/dev/agent/locked",
  "scripts/dev/agent/warm-main",
  "scripts/dev/agent/warm-main-lib.mjs",
  "scripts/build/linux/build.sh",
  "scripts/build/linux/release.sh",
  "scripts/build/linux/update-verify.sh",
]);
const GPUI_INVARIANTS_SCAN_PATTERN = /^(?:(?:crates|engine|mobile|plugins|spec\/data|apps|scripts|tools\/checks|third_party\/gpui)\/.*\.(?:rs|mm|m|h|hh|c|cc|cpp|swift|kt|java|toml|json|ya?ml|js|cjs|mjs|ts|tsx|py|sh)|.*\.(?:rs|mm?|swift|psm?1|sh))$/s;
const ENTRY_GUARDS_SCAN_PATTERN = /\.(?:[cm]?js|m?ts)$/;
const CONTROL_START_SCAN_PATTERN = /^scripts\/.*\.(?:mjs|ps1)$/s;
const END_GROUP_SCAN_PATTERN = /^scripts\/(?:.*\.(?:mjs|js|py|sh)|(?:.*\/)?[^./]+)$/s;
const SCANNED_PATHS = new Map([
  ["apps/site/server/test/storage.test.mjs", /^infra\/(?:[^/]+\/hexclave\.deploy|shared)\.ts$/],
  ["scripts/lib/ci-status-watchers.test.mjs", /^scripts\/.*(?:\.test|-fixtures)\.mjs$/s],
  ["scripts/lib/scratch-git.test.mjs", /\.test\.(?:[cm]?js|ts)$|test.*\.py$/s],
  ["scripts/lib/packages.test.mjs", /^(?:scripts|apps\/docs\/scripts|tools\/checks|\.github|engine\/tests)\/.*\.[cm]?js$|^engine\/.*\.mjs$/s],
  ["scripts/build/linux/reauth-check.test.mjs", /^scripts\/.*\.[cm]?js$/s],
  ["scripts/release-notes-paths.test.mjs", /^(?:scripts|scripts\/release|\.github\/workflows)\/.*\.(?:sh|[cm]?js|py|ya?ml)$/s],
  ["scripts/lib/git-fetch.test.mjs", /^scripts\/dev\/agent\/film-[a-z-]+$/],
  ["scripts/dev/symbols/build-versions.test.mjs", /^(?:scripts|apps\/dashboard\/src)\/(?!.*\.test\.\w+$).*\.(?:tsx?|mjs)$/s],
  ["scripts/ci/app-types.test.mjs", /^apps\/(?:site|dashboard)\/(?:[^/]+\.(?:ts|mjs)|(?:src|scripts)\/.*\.(?:tsx?|m?js|astro))$/s],
]);
const SCANNED_TEXT = new Map([
  ["scripts/dev/agent/run.test.mjs", [/^(?:scripts|infra|engine|packages|\.agents\/skills)\//, /gh auth (?:status)/]],
  ["scripts/dev/agent/start-workflow.test.mjs", [/^(?:(?:\.agents|\.github|scripts)\/|.*\/README\.md$)/, /gh workflow (?:run)\b|\/(?:dispatches)\b/]],
  ["scripts/ci/metal-toolchain.test.mjs", [/^(?:\.github|scripts)\//, /-downloadComponent (?:MetalToolchain)/]],
  ["scripts/lib/cargo-path.test.mjs", [/^(?:scripts|(?:apps|packages)\/[^/]+\/scripts)\/(?!.*\.test\.(?:[cm]?[jt]s|ps1)$)/s, /\.cargo\}?[\\/]bin|rustup(?:\.sh)?"?\s+target\s+add\b/i]],
  ["scripts/release/sparkle-key.test.mjs", [/^(?!docs\/|.*\.(?:md|mp4|wav|png|jpg)$)/s, /generate_(?:keys|appcast)|sign_(?:update)/, { skipsBinary: true }]],
]);
const PRIVACY_SCAN_PATTERN = /^(?:crates|engine|spec\/data)\/|^spec\/privacy\.md$|^spec\/data\/official-plugins\.json$/;
const OFFICIAL_PLUGINS_LINUX_IMPORTS = new Set(["scripts/build/linux/runtime_files.py", "scripts/build/linux/elf_fixture.py", "scripts/build/linux/interruptible.py"]);
const UBO_SOURCE_PATTERN = /^crates\/(?:app\/resources\/ubo\.sh|app\/src\/content_blocker\/|ui\/src\/settings\/data\.rs)/;
const MOBILE_OR_CLI_PATTERN = /^(?:apps\/(?:phone|android|ios)|packaging\/cli)\//;
const SCANNED_ONLY_APP_PATTERN = /^apps\/(?:bot|dashboard|videos)\//;
const DOT_CONFIG_PATTERN = /^\.(?:github|agents|config)\//;

export function readRootTestGlobs(pkgPath = "package.json") {
  const script = JSON.parse(readFileSync(pkgPath, "utf8")).scripts["test:root"];
  const tokens = script.trim().split(/\s+/);
  return tokens
    .slice(tokens.indexOf("--test") + 1)
    .filter((token) => !token.startsWith("-"))
    .map((token) => token.replace(/^"|"$/g, ""));
}

export function globToRegExp(glob) {
  const escaped = glob
    .replace(/[.+^${}()|[\]\\]/g, "\\$&")
    .replace(/\*\*\//g, "\u0001")
    .replace(/\*\*/g, "\u0000")
    .replace(/\*/g, "[^/]*")
    .replace(/\u0000/g, ".*")
    .replace(/\u0001/g, "(?:.*/)?");
  return new RegExp(`^${escaped}$`, "s");
}

export const PYTHON_SCRIPT_PATTERN = /\.py$|(?:^|\/)[^./]+$/s;

function textOnDisk(file) {
  try {
    return readFileSync(file, "utf8");
  } catch {
    return null;
  }
}

const mayRunPython = (file) => !file.startsWith("third_party/") && PYTHON_SCRIPT_PATTERN.test(file);
const runsPython = (file, textOf) => mayRunPython(file) && (file.endsWith(".py") || /^#!.*python/.test(textOf(file) ?? "#!python"));
const pickedByText = (file) => (mayRunPython(file) && !file.endsWith(".py")) || [...SCANNED_TEXT.values()].some(([paths]) => paths.test(file));

const isBinary = (text) => Buffer.from(text).subarray(0, 8000).includes(0);

export function changedTexts(changedFiles) {
  const texts = new Map((changedFiles ?? []).filter(pickedByText).map((file) => [file, textOnDisk(file)]));
  const absent = [...texts.keys()].filter((file) => texts.get(file) === null);
  if (absent.length) {
    const git = (args, options = {}) => spawnSync("git", args, {
      encoding: "utf8", maxBuffer: 1 << 28, ...options, env: { ...process.env, GIT_NO_LAZY_FETCH: "1", GIT_TERMINAL_PROMPT: "0" },
    });
    const tree = git(["ls-tree", "-r", "-z", "--full-tree", "HEAD"]);
    const listed = new Map([...(tree.stdout ?? "").matchAll(/(\d+) blob ([0-9a-f]+)\t([^\0]+)\0/g)].map(([, mode, blob, file]) => [file, { mode, blob }]));
    const inHead = absent.filter((file) => tree.status !== 0 || listed.has(file));
    for (const file of inHead) texts.set(file, undefined);
    const readable = inHead.filter((file) => listed.has(file) && listed.get(file).mode !== "120000").map((file) => [file, listed.get(file).blob]);
    const known = git(["cat-file", "--batch-check"], { input: readable.map(([, blob]) => `${blob}\n`).join("") }).stdout ?? "";
    const missing = [...known.matchAll(/^([0-9a-f]+) missing$/gm)].map(([, blob]) => blob);
    if (missing.length) {
      git(["-c", "fetch.negotiationAlgorithm=noop", "fetch", "-q", "--no-tags", "--no-write-fetch-head", "--recurse-submodules=no", "--no-filter", "--stdin", "origin"], { input: `${missing.join("\n")}\n`, timeout: 45_000 });
    }
    for (const [file, blob] of readable) {
      const { status, stdout } = git(["cat-file", "blob", blob]);
      if (status === 0) texts.set(file, stdout);
    }
  }
  return (file) => (texts.has(file) ? texts.get(file) : textOnDisk(file));
}

export function selectGlobs({ eventName, fullCi, allGlobs, changedFiles, textOf = textOnDisk }) {
  if (eventName !== "pull_request" || fullCi === "true") {
    return { full: true, globs: allGlobs };
  }
  if (!changedFiles || !changedFiles.length) {
    return { full: true, globs: allGlobs };
  }
  const selected = new Set();
  const rootTests = allGlobs.map(globToRegExp);
  const checkFolders = [...CHECK_FOLDERS.values()];
  for (const file of changedFiles) {
    if (FULL_RUN_FILES.has(file) || file.startsWith("scripts/lib/") || file.startsWith("scripts/ci/")) {
      return { full: true, globs: allGlobs };
    }
    if (rootTests.some((pattern) => pattern.test(file)) || checkFolders.some((folder) => file.startsWith(`${folder}/`))) {
      selected.add("scripts/ci/select-root-tests.test.mjs");
    }
    if (pipefailLintScans(file)) selected.add("tools/checks/lint-pipefail-readers.test.mjs");
    if (GPUI_INVARIANTS_SCAN_PATTERN.test(file)) selected.add("tools/checks/invariants.test.mjs");
    if (PRIVACY_SCAN_PATTERN.test(file)) selected.add("tools/checks/privacy-endpoints.test.mjs");
    if (PYTHON_SCRIPT_PATTERN.test(file)) selected.add("scripts/python-pools.test.mjs");
    if (ENTRY_GUARDS_SCAN_PATTERN.test(file)) selected.add("scripts/lib/entry-guards.test.mjs");
    if (CONTROL_START_SCAN_PATTERN.test(file)) selected.add("scripts/lib/control-start.test.mjs");
    if (END_GROUP_SCAN_PATTERN.test(file)) selected.add("scripts/lib/end-group.test.mjs");
    if (runsPython(file, textOf)) selected.add("engine/scripts/fetch-ci-engine.test.mjs");
    for (const [testFile, paths] of SCANNED_PATHS) if (paths.test(file)) selected.add(testFile);
    for (const [testFile, [paths, text, { skipsBinary = false } = {}]] of SCANNED_TEXT) {
      if (!paths.test(file)) continue;
      const found = textOf(file);
      if (found === undefined || (text.test(found ?? "") && !(skipsBinary && isBinary(found)))) selected.add(testFile);
    }
    if (TEST_FILE_PATTERN.test(file)) {
      selected.add("scripts/ci/parity-tests.test.mjs");
      selected.add("scripts/ci/promises.test.mjs");
    }
    if ((GPUI_CORE_PATTERN.test(file) && !file.startsWith("crates/app/assets/offline-game")) || GPUI_MANIFEST_FILES.has(file)) {
      selected.add("tools/checks/invariants.test.mjs");
      selected.add("tools/checks/ux-invariants.test.mjs");
      selected.add("scripts/check.test.mjs");
      selected.add("scripts/ci/workflow-embeds.test.mjs");
      if (GPUI_MANIFEST_FILES.has(file) || WORKFLOW_PATHS_CRATE_TRIGGER.test(file)) {
        selected.add("scripts/ci/workflow-paths.test.mjs");
      }
      selected.add("scripts/ci/parity-tests.test.mjs");
      selected.add("scripts/ci/promises.test.mjs");
      selected.add("engine/scripts/op-coverage.test.mjs");
      selected.add("tools/checks/security/boundaries.test.mjs");
      if (UBO_SOURCE_PATTERN.test(file)) {
        selected.add("engine/tests/ubo-*.test.mjs");
      }
    } else if (file.startsWith("engine/") || file.startsWith("crates/app/assets/offline-game") || file.startsWith("engine/")) {
      selected.add("engine/*.test.mjs");
      selected.add("engine/tests/*.test.mjs");
      selected.add("engine/scripts/*.test.mjs");
      selected.add("tools/checks/invariants.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
      selected.add("scripts/ci/engine-trust.test.mjs");
      selected.add("engine/windows/tests/*.test.mjs");
      selected.add("scripts/build/macos*.test.mjs");
      selected.add("scripts/release/engine-checks.test.mjs");
      selected.add("scripts/release/shipped-engine.test.mjs");
      selected.add("tools/checks/security/boundaries.test.mjs");
    } else if (file.startsWith("packages/")) {
      selected.add("engine/tests/*.test.mjs");
      selected.add("tools/checks/invariants.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
      selected.add("scripts/ci/parity-tests.test.mjs");
      selected.add("scripts/ci/promises.test.mjs");
      selected.add("tools/checks/security/boundaries.test.mjs");
      selected.add("apps/site/src/**/*.test.ts");
    } else if (file.startsWith("apps/site/") || file.startsWith("infra/site/") || file === "scripts/perf/vs-browsers.md") {
      selected.add("apps/site/src/**/*.test.ts");
      selected.add("scripts/release-notes-paths.test.mjs");
      selected.add("apps/docs/scripts/cli-examples.test.mjs");
      if (file.startsWith("apps/site/src/assets/")) selected.add("tools/checks/invariants.test.mjs");
    } else if (file.startsWith("tools/brand/")) {
      selected.add("tools/checks/invariants.test.mjs");
    } else if (file.startsWith("apps/docs/") || file.startsWith("infra/docs/") || file.startsWith("infra/hexclave-cli/")) {
      selected.add("apps/docs/scripts/*.test.mjs");
      selected.add("scripts/ci/infra-deploy.test.mjs");
    } else if (file.startsWith("infra/dashboard/")) {
      selected.add("scripts/ci/infra-deploy.test.mjs");
    } else if (file.startsWith("apps/vault/") || file.startsWith("infra/vault/")) {
      selected.add("scripts/ci/parity-tests.test.mjs");
      selected.add("scripts/ci/promises.test.mjs");
    } else if (file.startsWith("spec/data/official-plugins") || file.startsWith("tools/checks/security/")) {
      if (file === "spec/data/official-plugins.json") selected.add("apps/docs/scripts/cli-examples.test.mjs");
      selected.add("tools/checks/security/boundaries.test.mjs");
      selected.add("engine/tests/*.test.mjs");
      selected.add("scripts/release/official-plugins.test.mjs");
      selected.add("scripts/release/official-signatures.test.mjs");
      selected.add("tools/checks/invariants.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (MOBILE_OR_CLI_PATTERN.test(file)) {
      selected.add("scripts/ci/parity-tests.test.mjs");
      selected.add("scripts/ci/promises.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (SCANNED_ONLY_APP_PATTERN.test(file)) {
      continue;
    } else if (file.startsWith("extras/")) {
      selected.add("integrations/raycast/src/scripts.test.ts");
      selected.add("tools/checks/invariants.test.mjs");
    } else if (DOT_CONFIG_PATTERN.test(file)) {
      selected.add("scripts/ci/*.test.mjs");
      selected.add("tools/checks/invariants.test.mjs");
      selected.add("scripts/release/*.test.mjs");
      selected.add("engine/engine-key.test.mjs");
    } else if (file.startsWith("tools/checks/")) {
      selected.add("tools/checks/**/*.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (file.startsWith("scripts/dev/agent/")) {
      selected.add("scripts/dev/agent/*.test.mjs");
      if (CARGO_PATH_CONSUMERS.has(file)) selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (file.startsWith("scripts/perf/")) {
      selected.add("scripts/perf/**/*.test.mjs");
    } else if (file.startsWith("scripts/build/linux/") || file.startsWith("scripts/linux/")) {
      selected.add("scripts/build/linux/*.test.mjs");
      selected.add("tools/checks/invariants.test.mjs");
      if (OFFICIAL_PLUGINS_LINUX_IMPORTS.has(file)) selected.add("scripts/release/official-plugins.test.mjs");
      if (CARGO_PATH_CONSUMERS.has(file)) selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (file.startsWith("scripts/release/") || file.startsWith("packaging/macos/") || file.startsWith("packaging/nix/")) {
      selected.add("scripts/release/*.test.mjs");
      selected.add("scripts/release-notes-paths.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (file.startsWith("scripts/build/windows/") || file.startsWith("packaging/windows/")) {
      selected.add("scripts/build/windows/**/*.test.mjs");
      selected.add("scripts/windows/engine/**/*.test.mjs");
      selected.add("engine/engine-key.test.mjs");
      selected.add("tools/checks/invariants.test.mjs");
    } else if (file.startsWith("scripts/engine/")) {
      selected.add("scripts/engine/*.test.mjs");
    } else if (file.startsWith("scripts/dev/symbols/")) {
      selected.add("scripts/dev/symbols/*.test.mjs");
      selected.add("scripts/dev/symbolicate-crash.test.mjs");
    } else if (file.startsWith("scripts/dev/test-lab/")) {
      selected.add("scripts/dev/test-lab/*.test.mjs");
    } else if (file.startsWith("scripts/")) {
      selected.add("scripts/*.test.mjs");
      selected.add("scripts/build/*.test.mjs");
      selected.add("scripts/dev/*.test.mjs");
      selected.add("tools/checks/*.test.mjs");
      selected.add("scripts/ci/workflow-paths.test.mjs");
    } else if (file.startsWith("spec/")) {
      selected.add("scripts/ci/parity-tests.test.mjs");
      selected.add("scripts/ci/promises.test.mjs");
      selected.add("tools/checks/security/boundaries.test.mjs");
    } else {
      return { full: true, globs: allGlobs };
    }
  }
  return { full: false, globs: [...selected] };
}

export function namedPaths(testFile, source) {
  const named = new Set();
  for (const [, double, single, template] of source.matchAll(/"([^"\n]*)"|'([^'\n]*)'|`([^`$\n]*)`/g)) {
    const literal = double ?? single ?? template;
    if (!literal || literal.includes("*")) continue;
    const path = posix.normalize(/^\.\.?\//.test(literal) ? posix.join(posix.dirname(testFile), literal) : literal).replace(/\/+$/, "");
    if (path !== "." && !path.startsWith("../")) named.add(path);
  }
  return named;
}

export function namesFile(named, file, folderDepth = 2) {
  if (named.has(file)) return true;
  for (let end = file.lastIndexOf("/"); end > 0; end = file.lastIndexOf("/", end - 1)) {
    const folder = file.slice(0, end);
    if (folder.split("/").length >= folderDepth && named.has(folder)) return true;
  }
  return false;
}

export function scopedTestFiles({ globs, allGlobs, changedFiles, expand, namedPathsOf }) {
  const selected = expand(globs);
  const all = expand(allGlobs);
  if (!selected || !all) return null;
  const files = new Set(selected);
  for (const testFile of all) {
    if (files.has(testFile)) continue;
    const named = namedPathsOf(testFile);
    if (changedFiles.some((file) => namesFile(named, file))) files.add(testFile);
  }
  return [...files].sort();
}

export function needsMac(testFile, source) {
  return COMPARES_WITH_MAC.test(source) && !SAME_ON_LINUX.has(testFile);
}

const macNames = new Map();

function macNamedPaths(testFile, source) {
  const known = macNames.get(testFile);
  if (known?.source === source) return known.named;
  const named = namedPaths(testFile, source);
  macNames.set(testFile, { source, named });
  return named;
}

export function macTestFiles({ changedFiles, sources }) {
  const tests = [...sources].filter(([testFile, source]) => needsMac(testFile, source));
  const all = !changedFiles || changedFiles.includes(MAC_WORKFLOW);
  const read = (changedFiles ?? []).filter((file) => MAC_SOURCE_PATTERN.test(file) && !TEST_FILE_PATTERN.test(file));
  return tests.filter(([testFile, source]) => {
    if (all || changedFiles.includes(testFile)) return true;
    const named = macNamedPaths(testFile, source);
    if (changedFiles.some((file) => named.has(file))) return true;
    const script = testFile.replace(/\.test\.[cm]?[jt]s$/, "");
    return read.some((file) => file === script || file.startsWith(`${script}.`) || file.startsWith(`${script}-`) || namesFile(named, file, /^scripts\/(?:dev|build)\//.test(file) ? 4 : 3));
  }).map(([testFile]) => testFile).sort();
}

function selectedMacTests() {
  const files = expandFromGitTree(readRootTestGlobs());
  if (!files) throw new Error("git couldn't list this checkout's files");
  const changedFiles = process.env.FULL_CI === "true" ? null : readChangedFiles();
  return macTestFiles({ changedFiles, sources: new Map(files.map((file) => [file, testSource(file)])) });
}

const CHECK_FOLDERS = new Map([["tools/checks/invariants.test.mjs", "tools/checks/invariants"]]);

export function testSource(testFile) {
  const source = readFileSync(testFile, "utf8");
  const folder = CHECK_FOLDERS.get(testFile);
  if (!folder || !existsSync(folder)) return source;
  const fromTest = (path) => `./${posix.relative(posix.dirname(testFile), posix.join(folder, path))}`;
  const checks = readdirSync(folder).filter((name) => name.endsWith(".mjs")).sort().map((name) => {
    const check = readFileSync(`${folder}/${name}`, "utf8").replace(/(["'`])(\.\.?\/[^"'`\n]*)\1/g, (_, quote, path) => `${quote}${fromTest(path)}${quote}`);
    return `"${folder}/${name}";\n${check}`;
  });
  return [source, ...checks].join("\n");
}

function namedPathsOnDisk(testFile) {
  try {
    return namedPaths(testFile, testSource(testFile));
  } catch {
    return new Set();
  }
}

function readChangedFiles() {
  let event;
  try {
    event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
  } catch {
    return null;
  }
  const git = (...args) => spawnSync("git", args, {
    encoding: "utf8", env: { ...process.env, GIT_NO_LAZY_FETCH: "1" },
  });
  let base;
  if (process.env.GITHUB_EVENT_NAME === "pull_request") {
    if (event.pull_request?.changed_files >= 3000) return null;
    const head = git("rev-parse", "--verify", "HEAD^2");
    if (head.status !== 0 || head.stdout.trim() !== event.pull_request?.head?.sha) return null;
    base = "HEAD^1";
  } else if (process.env.GITHUB_EVENT_NAME === "push" && !event.forced) {
    const candidate = process.env.BASE_SHA;
    if (!/^[0-9a-f]{40}$/.test(candidate) || /^0+$/.test(candidate)) return null;
    base = candidate;
  } else {
    return null;
  }
  const diff = git("diff", "--no-renames", "--name-only", "-z", base, "HEAD", "--");
  return diff.status === 0 && diff.stdout ? diff.stdout.split("\0").filter(Boolean) : null;
}

function runScope() {
  const files = readChangedFiles();
  const filters = JSON.parse(process.env.FILTERS);
  for (const [name, globs] of Object.entries(filters)) {
    const patterns = globs.map(globToRegExp);
    const run = !files || files.some((file) => patterns.some((pattern) => pattern.test(file)));
    appendFileSync(process.env.GITHUB_OUTPUT, `${name}=${run}\n`);
  }
}

function expandFromGitTree(globs) {
  const tree = spawnSync("git", ["ls-tree", "-r", "--name-only", "HEAD"], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (tree.status !== 0) return null;
  const tracked = tree.stdout.split("\n").filter(Boolean);
  const patterns = globs.map(globToRegExp);
  return tracked.filter((file) => patterns.some((pattern) => pattern.test(file))).sort();
}

function expandFromDisk(globs) {
  if (typeof fs.globSync !== "function") {
    return expandFromGitTree(globs) ?? [];
  }
  const files = new Set();
  for (const glob of globs) {
    for (const match of fs.globSync(glob)) {
      files.add(match.replace(/\\/g, "/"));
    }
  }
  return [...files].sort();
}

const FILLS_A_RUNNER = new Set([
  "scripts/build/linux/crash-report-test.test.mjs",
  "scripts/build/linux/smoke-wayland-input.test.mjs",
  "scripts/build/linux/smoke-wayland.test.mjs",
  "scripts/release/signed-carryover.test.mjs",
]);

export const fillsARunner = (unit) => FILLS_A_RUNNER.has(unit.split("#")[0]);

export function chooseShards({ full, files, penalty = 0 }) {
  if (full || !files) return FULL_RUN_SHARDS;
  const seconds = files.reduce((sum, file) => sum + fileWeight(file), penalty);
  return FULL_RUN_SHARDS.slice(0, Math.max(1, Math.ceil(seconds / (SHARD_SECONDS * SHARD_WORKERS))));
}

export function testUnits(files, partsOf = TEST_PARTS) {
  return files.flatMap((file) => {
    const parts = partsOf[file] ?? 1;
    return parts === 1 ? [file] : Array.from({ length: parts }, (_, index) => `${file}#${index + 1}/${parts}`);
  });
}

export function fileWeight(unit) {
  const [file, part] = unit.split("#");
  return (HEAVY_SECONDS[file] ?? 0.5) / (part ? TEST_PARTS[file] : 1);
}

export const macTestUnits = (files) => testUnits(files, MAC_PARTS);

export function macWeight(unit) {
  const [file, part] = unit.split("#");
  return (MAC_SECONDS[file] ?? MAC_FILE_SECONDS) / (part ? MAC_PARTS[file] : 1);
}

export function shardOnePenalty({ RUN_DOCS, RUN_PIN }) {
  return SHARD_ONE_BASE_PENALTY
    + (RUN_DOCS === "true" ? SHARD_ONE_DOCS_PENALTY : 0)
    + (RUN_PIN === "true" ? SHARD_ONE_PIN_PENALTY : 0);
}

export function partitionFiles(files, totalShards, penalty = 0, weigh = fileWeight) {
  const buckets = Array.from({ length: totalShards }, (_, index) => ({
    weight: index === 0 ? penalty : 0,
    fillers: index === 0 && penalty > SHARD_ONE_BASE_PENALTY ? 1 : 0,
    files: [],
  }));
  const ranked = [...files].sort((a, b) => fillsARunner(b) - fillsARunner(a) || weigh(b) - weigh(a) || a.localeCompare(b));
  for (const file of ranked) {
    const filler = Number(fillsARunner(file));
    const target = buckets.reduce((best, bucket) => ((filler && bucket.fillers - best.fillers) || bucket.weight - best.weight) < 0 ? bucket : best);
    target.weight += weigh(file);
    target.fillers += filler;
    target.files.push(file);
  }
  return buckets;
}

export function skipExpected(reason, platform = process.platform) {
  return (platform !== "darwin" && NEEDS_A_MAC.test(reason)) || (platform !== "linux" && NEEDS_LINUX.test(reason)) || [...RUN_BY_ANOTHER_WORKFLOW, ...RUN_BY_NO_JOB_YET].some((known) => known.test(reason));
}

export function macSkipLeftOut(file, source, reason, platform = process.platform) {
  return platform !== "darwin" && NEEDS_A_MAC.test(reason) && !RUN_BY_HAND.test(reason) && !needsMac(file, source);
}

export function knownIssueNotices(output, issues) {
  let catalog = issues;
  if (catalog === undefined) {
    try {
      catalog = JSON.parse(readFileSync(KNOWN_ISSUES, "utf8"));
    } catch {
      return [];
    }
  }
  if (!catalog || typeof catalog !== "object") return [];
  return Object.entries(catalog).flatMap(([issue, entry]) => (entry?.output ?? []).filter((text) => output.includes(text))
    .map((text) => `::notice::KNOWN ISSUE #${issue}: ${text} has failed before, see https://github.com/ardia-browser/ardia/issues/${issue}`));
}

function processFamily(pid) {
  const table = spawnSync("ps", ["-A", "-o", "pid=,ppid=,pgid=,etime=,args="], { encoding: "utf8", maxBuffer: 1 << 26 }).stdout ?? "";
  const rows = [...table.matchAll(/^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s+(.*)$/gm)].map(([, id, parent, group, age, args]) => ({ pid: Number(id), parent: Number(parent), group: Number(group), age, args, depth: 0 }));
  const family = [];
  const add = (row, depth) => {
    if (family.includes(row)) return;
    family.push(Object.assign(row, { depth }));
    for (const child of rows.filter(({ parent }) => parent === row.pid)) add(child, depth + 1);
  };
  for (const row of rows.filter((each) => each.pid === pid)) add(row, 0);
  for (const row of rows.filter(({ group }) => group === pid)) add(row, 1);
  return family;
}

export function whatHangs(progress, family) {
  const events = progress.split("\n").filter((line) => line.endsWith("}")).map((line) => JSON.parse(line));
  const finished = events.filter((event) => event.finished);
  const ended = new Set(finished.map((event) => event.finished));
  const running = events.filter((event) => event.started && !ended.has(event.started));
  const tests = running.length ? `Still running: ${running.map(({ name }) => `"${name}"`).join(", ")}`
    : finished.length ? `No test was running, the last one that finished was "${finished.at(-1).name}"`
      : "No test had started, so the file itself hangs while it loads";
  return [`${tests} (${finished.length} finished)`, "Its processes, with how long each has run:", ...family.map(({ pid, depth, age, args }) => `  ${"  ".repeat(depth)}${pid} ${age} ${args.length > 200 ? `${args.slice(0, 80)} … ${args.slice(-120)}` : args}`)].join("\n");
}

function stop(child, family) {
  for (const pid of [...family.map((row) => row.pid), child.pid, -child.pid]) {
    try {
      process.kill(pid, "SIGKILL");
    } catch {}
  }
}

const jsonLines = (path) => existsSync(path) ? readFileSync(path, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line)) : [];

export function runTestFile(unit, { cwd = process.cwd(), names = [] } = {}) {
  const [file, part] = unit.split("#");
  return new Promise((resolve) => {
    const started = Date.now();
    const chunks = [];
    const reports = mkdtempSync(join(tmpdir(), "root-test-"));
    const skipped = join(reports, "skipped");
    const failed = join(reports, "failed");
    const progress = join(reports, "progress");
    const child = spawn(process.execPath, [
      "--no-warnings", ...(part ? ["--import", TEST_PART] : []), "--import", TEST_PROGRESS, "--test",
      "--test-reporter=spec", "--test-reporter-destination=stdout",
      `--test-reporter=${SKIP_REPORTER}`, `--test-reporter-destination=${skipped}`,
      `--test-reporter=${FAILURE_REPORTER}`, `--test-reporter-destination=${failed}`,
      ...names.map((name) => `--test-name-pattern=^${name.replace(/[\\^$.*+?()[\]{}|/]/g, "\\$&")}$`),
      file,
    ], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      env: { ...process.env, ROOT_TEST_PROGRESS: progress, ...(part ? { ROOT_TEST_PART: part } : {}) },
      detached: true,
    });
    let timedOut = false;
    child.stdout.on("data", (chunk) => chunks.push(chunk));
    child.stderr.on("data", (chunk) => chunks.push(chunk));
    const limit = Number(process.env.ROOT_TEST_FILE_TIMEOUT_MS) || FILE_TIMEOUT_MS;
    const giveUp = () => {
      timedOut = true;
      const family = processFamily(child.pid);
      const seen = existsSync(progress) ? readFileSync(progress, "utf8") : "";
      chunks.push(Buffer.from(`\n${file} didn't finish within ${limit / 1000} s, so it was stopped\n${whatHangs(seen, family)}\n`));
      stop(child, family);
      child.stdout.destroy();
      child.stderr.destroy();
    };
    const startsWith = process.env.ROOT_TEST_FILE_TIMEOUT_STARTS_WITH;
    let deadline = startsWith ? undefined : setTimeout(giveUp, limit);
    const watch = startsWith && setInterval(() => {
      if (!existsSync(startsWith)) return;
      clearInterval(watch);
      deadline = setTimeout(giveUp, limit);
    }, 20);
    child.on("close", (code, signal) => {
      clearInterval(watch);
      clearTimeout(deadline);
      const output = Buffer.concat(chunks).toString("utf8");
      const skips = timedOut ? [] : jsonLines(skipped);
      const failures = code === 0 || timedOut ? [] : jsonLines(failed);
      rmSync(reports, { recursive: true, force: true });
      const surprises = process.env.CI ? skips.filter(({ reason }) => !skipExpected(reason) || macSkipLeftOut(file, testSource(file), reason)) : [];
      resolve({
        file,
        name: part ? `${file} part ${part}` : file,
        code: (code ?? 1) || Number(timedOut || surprises.length > 0),
        signal,
        durationMs: Date.now() - started,
        output,
        skips,
        surprises,
        failures,
        timedOut,
      });
    });
  });
}

function cpuTimes() {
  const times = cpus().map((cpu) => cpu.times);
  return { idle: times.reduce((sum, { idle }) => sum + idle, 0), all: times.reduce((sum, each) => sum + Object.values(each).reduce((a, b) => a + b, 0), 0) };
}

function cpuBusy(before, after) {
  return Math.round(100 * (1 - (after.idle - before.idle) / Math.max(1, after.all - before.all)));
}

function longestTest(output) {
  const [longest] = [...output.matchAll(/^\s*[✔✖] (.+) \(([\d.]+)ms\)$/gmu)].sort((a, b) => b[2] - a[2]);
  return longest ? `, longest ${(longest[2] / 1000).toFixed(1)}s "${longest[1]}"` : "";
}

async function runPool(files, concurrency) {
  const results = [];
  let cursor = 0;
  const workerCount = Math.min(concurrency, files.length);
  const workers = Array.from({ length: workerCount }, async () => {
    while (cursor < files.length) {
      const outcome = await runTestFile(files[cursor++]);
      const { file, name: label } = outcome;
      results.push(outcome);
      const seconds = (outcome.durationMs / 1000).toFixed(2);
      if (outcome.code === 0) {
        console.log(`PASS ${label} (${seconds}s)`);
      } else {
        console.error(`FAIL ${label} (${seconds}s, exit=${outcome.code}${outcome.signal ? `, signal=${outcome.signal}` : ""})`);
        if (outcome.output) process.stderr.write(outcome.output.endsWith("\n") ? outcome.output : `${outcome.output}\n`);
        for (const notice of knownIssueNotices(outcome.output)) console.error(notice);
      }
      for (const { name, reason } of outcome.skips) console.log(`  SKIP ${name}: ${reason || "no reason given"}`);
      for (const { name, reason } of outcome.surprises) console.error(`::error file=${file}::"${name}" didn't run in CI: ${reason || "no reason given"}. Give this job what the test needs, list the reason in scripts/ci/select-root-tests.mjs, or, for a test only a Mac runs, compare process.platform with "darwin" in the file so _os-macos.yml finds it`);
    }
  });
  await Promise.all(workers);
  return results;
}

function shardSettings() {
  const count = (value, fallback) => Math.max(1, Number.parseInt(value ?? "", 10) || fallback);
  const { SHARD, SHARDS, TEST_CONCURRENCY } = process.env;
  return { shard: count(SHARD, 1), totalShards: count(SHARDS, 1), concurrency: count(TEST_CONCURRENCY, availableParallelism()) };
}

function slowestUnits(outcomes) {
  const slowest = [...outcomes].sort((a, b) => b.durationMs - a.durationMs).slice(0, 5);
  return `Slowest: ${slowest.map((item) => `${item.name} (${(item.durationMs / 1000).toFixed(1)}s${longestTest(item.output)})`).join("\n  ")}`;
}

function runPlan() {
  const allGlobs = readRootTestGlobs();
  const changedFiles = process.env.EVENT_NAME === "pull_request" && process.env.FULL_CI !== "true" ? readChangedFiles() : null;
  const { full, globs } = selectGlobs({
    eventName: process.env.EVENT_NAME ?? "",
    fullCi: process.env.FULL_CI ?? "",
    allGlobs,
    changedFiles,
    textOf: changedTexts(changedFiles),
  });
  const files = full ? null : scopedTestFiles({ globs, allGlobs, changedFiles, expand: expandFromGitTree, namedPathsOf: namedPathsOnDisk });
  const shards = chooseShards({ full, files, penalty: shardOnePenalty(process.env) });
  console.log(`Planned root tests: full=${full} files=${files ? files.length : "all"} shards=${JSON.stringify(shards)}`);
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `repo_shards=${JSON.stringify(shards)}\n`);
  }
}

function runMacPlan() {
  const files = selectedMacTests();
  console.log(`Mac tests this change needs: ${files.length ? files.join(", ") : "none"}`);
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `mac=${files.length > 0}\n`);
}

async function runMacTests() {
  if (process.platform !== "darwin") throw new Error("--run-mac needs a Mac");
  const files = selectedMacTests();
  if (!files.length) throw new Error("no Mac tests were selected, though the plan started this job");
  const { shard, totalShards, concurrency } = shardSettings();
  if (shard > totalShards) throw new Error(`there is no shard ${shard} of ${totalShards}`);
  const units = macTestUnits(files);
  const assigned = partitionFiles(units, totalShards, 0, macWeight)[shard - 1].files;
  console.log(`Shard ${shard}/${totalShards}: running ${assigned.length}/${units.length} parts of ${files.length} Mac test files (concurrency=${concurrency})`);
  const started = Date.now();
  const outcomes = await runPool(assigned, concurrency);
  const failed = outcomes.filter((outcome) => outcome.code !== 0);
  console.log(`Shard ${shard}/${totalShards} finished in ${((Date.now() - started) / 1000).toFixed(1)}s: ${outcomes.length - failed.length} passed, ${failed.length} failed`);
  if (outcomes.length) console.log(slowestUnits(outcomes));
  if (failed.length) {
    console.error(`Failed files: ${failed.map((item) => item.name).join(", ")}`);
    process.exitCode = 1;
  }
}

async function runNamedTests(files) {
  if (!files.length) throw new Error("--files needs the test files to run");
  const failed = (await runPool(files, availableParallelism())).filter((outcome) => outcome.code !== 0);
  console.log(`${files.length - failed.length} of ${files.length} test files passed`);
  if (failed.length) {
    console.error(`Failed files: ${failed.map((item) => item.file).join(", ")}`);
    process.exitCode = 1;
  }
}

async function runTests() {
  const allGlobs = readRootTestGlobs();
  const changedFiles = process.env.EVENT_NAME === "pull_request" && process.env.FULL_CI !== "true" ? readChangedFiles() : null;
  const { full, globs } = selectGlobs({
    eventName: process.env.EVENT_NAME ?? "",
    fullCi: process.env.FULL_CI ?? "",
    allGlobs,
    changedFiles,
    textOf: changedTexts(changedFiles),
  });
  const files = full ? expandFromDisk(globs) : scopedTestFiles({ globs, allGlobs, changedFiles, expand: expandFromDisk, namedPathsOf: namedPathsOnDisk });
  const { shard, totalShards, concurrency } = shardSettings();
  const penalty = totalShards > 1 ? shardOnePenalty(process.env) : 0;
  const units = testUnits(files);
  const buckets = partitionFiles(units, totalShards, penalty);
  const assigned = buckets[shard - 1]?.files ?? [];
  console.log(`Shard ${shard}/${totalShards}: running ${assigned.length}/${units.length} parts of ${files.length} test files (full=${full}, concurrency=${concurrency})`);
  if (!assigned.length) {
    console.log("No test files assigned to this shard.");
    return;
  }
  const started = Date.now();
  const before = cpuTimes();
  const outcomes = await runPool(assigned, concurrency);
  let failed = outcomes.filter((outcome) => outcome.code !== 0);
  if (failed.length) failed = await (await import("./main-already-fails.mjs")).withoutMainsFailures(failed, { run: runTestFile });
  const elapsed = ((Date.now() - started) / 1000).toFixed(1);
  console.log(`Shard ${shard}/${totalShards} finished in ${elapsed}s: ${outcomes.length - failed.length} passed, ${failed.length} failed, CPU ${cpuBusy(before, cpuTimes())}% busy`);
  console.log(slowestUnits(outcomes));
  if (failed.length) {
    console.error(`Failed files: ${failed.map((item) => item.name).join(", ")}`);
    process.exitCode = 1;
  }
}

const isMain = process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url));
if (isMain) {
  if (process.argv.includes("--scope")) {
    runScope();
  } else if (process.argv.includes("--plan")) {
    runPlan();
  } else if (process.argv.includes("--run")) {
    await runTests();
  } else if (process.argv[2] === "--files") {
    await runNamedTests(process.argv.slice(3));
  } else if (process.argv.includes("--plan-mac")) {
    runMacPlan();
  } else if (process.argv.includes("--run-mac")) {
    await runMacTests();
  } else {
    console.error("Usage: node scripts/ci/select-root-tests.mjs <--scope|--plan|--run|--files FILE…|--plan-mac|--run-mac>");
    process.exitCode = 64;
  }
}
