# Testing

`pnpm test` at the root runs every workspace package's tests through Turbo, then the root's own `node --test` (`test:root`
in `package.json`) over `extras/raycast-ardia/src/scripts.test.ts`, `scripts/**/*.test.mjs`, `engine/*.test.mjs`,
`packages/ardiacore/tests/*.test.mjs`, `apps/site/src/**/*.test.ts`, `apps/docs/scripts/*.test.mjs` and
`apps/browser/src/boundaries.test.mjs`. Turbo caches the results; a cold run spends most of its time in `swift test`'s
first build. Each area also runs on its own:

| Area | Command | What runs |
| --- | --- | --- |
| `crates/` (GPUI desktop) | `scripts/gpui-checks.sh --touched fmt lint clippy test` | Formatting, pattern lint, Clippy and Rust tests for touched crates (`.agents/guides/gpui-checks.md`) |
| Conventions & invariants | `node apps/browser/src/conventions.test.mjs` and `node --test scripts/gpui-invariants.test.mjs` | Repo-wide conventions, dead agent-doc path check, dated skips and GPUI/Rust static invariants (`.github/workflows/conventions.yml`). A new GPUI check goes in its own file in `scripts/gpui-invariants/`; the command above finds it, and `scripts/lib/gpui-source.mjs` has the shared helpers |
| Verus proofs (PDD Kit) | `pdd-kit tool verus trust --crate crates/ardia-sync-merge` | Verifies each crate with `[package.metadata.verus]`, its SPOTs and refuted twins, and requires a justified trust account (`.agents/guides/formal-verification.md`, `.github/workflows/verus.yml`) |
| `packages/core` | `pnpm --filter @ardia/core test` | `src/**/*.test.ts` |
| `packages/sync` | `pnpm --filter @ardia/sync test` | `swift test`, `node --test`, then the rename's launch migration end to end (`packages/sync/scripts/legacy-migration-e2e.mjs`) |
| `packages/shaders` | `node packages/shaders/scripts/meadow.mjs --check` | Generated meadow shader check |
| `packages/ardiacore` | `node --test "packages/ardiacore/tests/*.test.mjs"` | Engine wiring, uBlock Origin filters/scriptlets and Chromium helper tests |
| `extras/raycast-ardia` | `node --test extras/raycast-ardia/src/scripts.test.ts` | AppleScript quoting and parsing |

End-to-end checks need a built app and are run by hand. Checks written in Node start their hidden instances through
`scripts/lib/instance.mjs`.

| Check | Run | Guards |
| --- | --- | --- |
| Release smoke test | `.claude/skills/release/scripts/gpui-smoke.sh` (the `release` skill; CI's `gpui-smoke`, `gpui-smoke-rn` and `gpui-update-smoke` jobs) | Every release, whole |
| Engine patches | `python3 engine/patches/series.py check` | The patch series reproduces the Chromium tree (`spec/engine/build.md`) |
| Native perf | `node scripts/benchmarks/desktop/native-bench.mjs --app <Release app> --out <dir>` | Launch, idle, memory, tab and window latency; the release perf gate (`scripts/benchmarks/perf/README.md`) |
| Password save offer | `node scripts/password-save-check.mjs <Ardia.app>` (Mac) | A sign-in on a real form makes the engine offer to save the login (`chromium-password-bubble-hook.patch`, #11119). Run it when that patch or its Chromium base changes |
| Saved password edit | `node scripts/password-edit-check.mjs <Ardia.app or Linux package folder>`; `--help` lists what it needs | A password edited in Settings is the one a login form then gets (#14142). On a Mac it runs only in a GitHub-hosted job and can't unlock Settings yet (#14418) |

For plugin restore measurements, add `--control <baseline app> --only launch --seed big --seed-plugin-journal` to the native benchmark. Both sides start each launch with an identical synthetic journal of 10,000 tab changes. Measure the regular one-tab template separately with `--only launch,idle --idle-one-tab --idle 15`. Run `--only launch --sample-startup --trace-startup startup,toplevel,loading,benchmark` separately to capture the first two seconds of native stacks from process discovery alongside the Chromium startup trace. Exclude instrumented launches from timing comparisons.

## CI

- **When you suspect two PRs clash**, `node scripts/agent/merge-check.mjs <head>` (or the manual `Merge check` workflow) merges the PR into the current `main` in a scratch
  checkout and runs the repository tests either side changed. Nothing else runs a finished PR again after `main`
  moves, which is how two green PRs broke `main` together (#13508). The Land gate doesn't require it (#16252). It took 9 to 32 s on a hosted runner. It doesn't
  compile Rust, so two PRs whose code clashes still need CI.
- `checks.yml` starts only on the paths one of its jobs reads. The `which checks run` job uses a local Git diff
  against the merge commit’s first parent on PRs and the previous tip on pushes. It selects `typecheck and tests`
  for workspace packages and `repository, vouch and stale tests` (`test:root`) for `scripts/`, `engine/`, `.github/`,
  `.claude/`, `packages/ardiacore/tests/`, the site, the release notes, `spec/dia-parity.md` and any test file
  (for the promises lock and the parity citations). Changes to `apps/docs/` also run the docs upload check.
  Every job runs if the diff is unavailable, the second parent differs from the PR head, a push is forced, a PR
  has at least 3,000 files, or `which checks run` fails. `scripts/ci/workflow-paths.test.mjs` keeps the
  trigger paths and the filters in step, follows the meadow check's site imports, and fails when a Linux fixture or a
  root test names a file its job doesn't start on. On a scoped PR, `select-root-tests.mjs --plan` and `--run` also add
  every root test whose source names a changed file or one of its folders (`namedPaths`), and every file
  `gpui-invariants.test.mjs` scans (its pub item corpus and AppKit sources) selects that test.
  A test that lists files another way, such as with `git ls-files "scripts/*.mjs"`, needs a rule in `SCANNED_PATHS`, or in
  `SCANNED_TEXT` when only files with a certain text can fail it, and a case in the selector's test.
  `scripts/ci/select-root-tests.test.mjs` fails when a root test names or scans a file that doesn't run it or start
  Checks. List a root file a test only writes into a temporary repo in its `FIXTURE_NAMES`, and build a folder you
  only use as a fixture with a template (`${top}/${folder}/`) so it does not route.
  A newer push cancels superseded jobs on `main` too.
- Checks runs the full root suite on ten Ubuntu shards. A scoped PR gets one to ten, enough to keep each shard's
  tests near `SHARD_SECONDS`. When changing the full count, update both coverage checks in `release.yml`. A file longer
  than that is listed in `TEST_PARTS`: `scripts/ci/root-test-part.mjs` runs every nth test of it in each part, so its
  tests can't rely on state an earlier test left. A suite that runs four scenarios at once is listed in
  `FILLS_A_RUNNER`, which spreads those over the shards. Refresh `HEAVY_SECONDS` in `scripts/ci/select-root-tests.mjs` from
  the median per-file timings in several full runs. Each shard computes the whole partition independently, so the
  shard 1 allowance uses fixed weights for four workers per runner, independent of local CPU availability.
- The root suite's checkout (`repo` in `checks.yml`) gets one minute, since GitHub sometimes stalls on its
  `blob:limit=300k` filter. A failed one doesn't fail the job: the next steps end the `git` it left running, empty the
  workspace and check out again with `blob:none` (#19220).
- **A rule `main` already fails**: when a rule in `scripts/ci/main-already-fails.json` fails on a pull request, `--run` runs
  it on the `main` it is merged into, too. The same findings there, in files the pull request doesn't touch, don't fail it
  (#18436). `main` stays strict, so fix it at once. List only a rule whose last assertion compares its whole list of
  findings: a rule that stops at its first one would hide a second.
- **Mac-only root tests**: `macos-scripts.yml` runs them on a Mac when a pull request changes the test, its script, a
  file the test names or a folder it names at least three levels deep. `select-root-tests.mjs` finds the tests by their
  `process.platform` comparison with `"darwin"`, so there is no list to update. Files it reads any other way run only
  before a release.
- **Skipped root tests**: the root test job prints a `SKIP` line for every test that skips, and fails on one whose
  reason isn't about needing a Mac or listed in `scripts/ci/select-root-tests.mjs`. Always give a skip a reason. Get Chromium from
  `scripts/lib/test-chromium.mjs` and a built uBlock Origin from `patchedUblock` in `scripts/lib/ublock-pinned.mjs`.
- Local `test:root` runs its files 12 at a time (`--test-concurrency=12` in `package.json`), so its wall time is the
  slowest file's. A root test file stays under about 30 s on a 4-vCPU runner: shrink a script's budgets through an
  environment variable it reads (`AC_LOCKED_SLICE` under `AC_LOCK_ROOT`, `APPCAST_DELTA_FETCH_PAUSE_SECONDS`) or an
  options field a module takes (`stageTimeoutMs` in the Wayland smoke's `runSmoke` options, set by `waylandOptions`),
  keeping one test on the production defaults, and split a file whose synchronous tests add up past that into
  several `*.test.mjs` files sharing a `*-fixtures.mjs` module (`ci-status`, `smoke-gpui`). Node runs
  the tests in one file one after another, and a test that blocks on `spawnSync` never overlaps another even in a
  concurrent `describe`. Node sorts the files it runs by path, so their order in `test:root` doesn't decide which
  start first.
- `conventions.yml` runs `apps/browser/src/conventions.test.mjs` (`.agents/guides/conventions.md` › The check),
  `apps/videos/scripts/check-design.mjs`, and the parity, schema, App Store Connect and plugin tests on every pull
  request and every push to `main`, with no paths filter and no install, so a file in a folder no other workflow
  watches is checked too (`scripts/gpui-invariants.test.mjs` runs in `checks.yml` `repo` / `test:root`).
  It also runs `scripts/ci/test-files-run.test.mjs`, which fails when no workflow that pull requests start runs a
  Node (`.test.ts`, `.test.mjs`) or shell (`.test.sh`) test, a Python test outside `packages/`, or a C++ test under
  `engine/`, `scripts/` or `crates/`: directly, through a script, package script or test it reaches, or through a Cargo
  target. A workflow that only `main`, a schedule or a person starts doesn't count. A path filter, a
  sparse checkout, a compile whose binary never runs, `cargo test --no-run`, `py_compile`, or `python3 x_test.py` on a
  file without `unittest.main()` doesn't count as running it. Neither does a command form it doesn't know: the failure
  prints the forms it knows, and a new wrapper is added to `scripts/ci/test-files-run.mjs`. A script counts only where
  a `run:` step, or another script that runs, invokes or sources it: `paths:`, `hashFiles`, `echo`, help text and `[
  -f … ]` don't. For a C++ file that a Python or Rust test names, it checks that the naming test runs and starts a
  compiler, not that it executes the result. It also fails on a source in a test folder that git ignores (a stub under
  `build/`, say), since a test that reads it passes only in your checkout: write that file to a scratch folder from
  the test. Wire a new test up rather than adding it to that file's `NOT_RUN` list, which takes a reason per entry and
  rejects stale ones. `scripts/ci/apt-update.test.mjs` beside it wants `--allow-releaseinfo-change` on every `sudo
  apt-get update`.
  `expiring-skips.yml` runs its expiry part every Monday and lists skips past their date, as warnings, in the run's
  summary.
- `conventions.yml` starts its test files through `node scripts/ci/select-root-tests.mjs --files …`, which stops a file after 120 s and names the test and the processes that were still running (#19050). `node --test` prints nothing about a file that hangs, and `--test-timeout` can't stop a test that waits in `spawnSync`.
- **`process.exit()` can freeze Node 24 for good** (nodejs/node#66171, not in a Node 24 release up to 24.24.0): it waits for V8's compile threads while one of them waits for the main thread. A script that CI or a release waits for sets `process.exitCode` and lets Node end by itself; `apps/iphone/scripts/asc.mjs` throws `Ended` for that (#19050).
- CI runs short jobs on GitHub's runners and heavy ones on Blacksmith; the [runner guide](ci-runners.md) lists which.
  On fresh Mac releases, `gpui-smoke`, `gpui-smoke-rn` and `gpui-invariants` consume the signed ZIP while `appcast-deltas` builds
  Sparkle updates on `macos-26`. Both `gpui-update-smoke` and `publish` require that feed.
  The release's `macos-tests` run on `blacksmith-6vcpu-macos-27`, except `signed`: `signed-carryover.test.mjs` skips itself
  anywhere but on GitHub's machines, so keep it in that suite.
  `intel-launch` stays on `blacksmith-6vcpu-macos-27` for Rosetta 2 (#10622). `engine-ci.yml` `pr-mac` and `main-mac` run on
  `blacksmith-12vcpu-macos-27` (`main-mac` overlaps `publish.sh`, using `AC_LOCK_ROOT=$dest/.locks`, with `mac_tree.sh pack`).
  Linux x64 uses 8 vCPUs for all `ci-package` builds, including full CI, and 16 vCPUs for versioned releases.
  Each non-release Linux display smoke and install suite runs on its own 8-vCPU Blacksmith runner (Arm64 smokes on the Arm one).
  Versioned Linux builds fan out to three free native packaging jobs per CPU. The tar lane runs X11 and
  Wayland and publishes Arch and CLI assets. On x64, Debian runs the Widevine and Debian smokes alongside
  its install test, while RPM and AppImage share the third runner. Keep each runner within two browser slots.
  To run `python3 -m unittest discover -s scripts/linux -p 'test_*.py'` on macOS, put Bash 5 and Python 3.12+
  on PATH for the container fixture's associative arrays and the tar extraction filter.
- `linux.yml` starts on what the Linux fixture suites read (the desktop packages' sources, the engine sources, its
  scripts, and the few Mac files the parity fixtures compare against, which `workflow-paths.test.mjs` finds in the
  suites and checks), not on the rest of the Mac, iPhone, Android or Windows native code; `windows-engine-inputs.yml`
  starts on the engine inputs `check_inputs.py` reads; `deploy.yml` starts on `main` only for paths one of its services
  deploys from. Its `docs` and `dashboard` jobs and the site's `build` run on `blacksmith-8vcpu-ubuntu-2404`.
- `gpui.yml` checks the GPUI workspace on Ubuntu and macOS, with native attached tests on macOS, Linux and
  Windows. The PR and release rules are in [GPUI CI](#gpui-ci).
- The heavy workflows (`mobile-core.yml`, `linux.yml`, `rust.yml`, `gpui.yml`, `engine-series.yml`) run their vouch
  `gate` job only for pull requests from forks. Pushes, manual runs and branches of this repository skip it and start
  the build at once. A newer push or pull request run cancels the one before it (`engine-series.yml` cancels only
  superseded pull request runs: each push runs on its own). A new manual run of a topic branch cancels the previous
  one in `linux.yml`, `kani.yml`, `linux-engine-fixtures.yml` and `perf-gate.yml`; other manual runs, and all on `main`,
  tags or with a version, each have their own group and are never cancelled.
- `linux-engine-fixtures.yml` lists the `scripts/lib` files its fixtures reach and leaves out `scripts/linux` tests and a few
  scripts none reaches. `workflow-paths.test.mjs` follows the names from the fixtures and fails when a reached file is missing.
- A push to main scopes `linux.yml`, `windows.yml` and `mobile-core.yml` from everything that changed since main's last
  green run of the same workflow, so a red or cancelled run's changes are covered by the next one. Without a green run to compare with,
  they build everything.
- Jobs on Blacksmith keep their `actions/cache` entries in Blacksmith's cache (25 GB per repo, least recently used
  entries over 7 days old evicted; `blacksmith cache list` or the Blacksmith dashboard shows them). GitHub's cache
  REST API doesn't see those, so `caches.yml` prunes only what GitHub's runners and Blacksmith's macOS runners save.
  The sweep prefers main's mobile Gradle, Android and prebuilt caches under pressure. Each Rust runner and target
  keeps its newest toolchain. When prefixes overlap, the longest one wins so iOS device and simulator caches coexist.

## iPhone password filling

Use a scratch sync chain and a development or simulator build made by
Build and run `apps/iphone` on a Mac simulator (`apps/iphone/AGENTS.md`). Enable simulated
Face ID through the device session, then turn on Settings › Passwords › Fill Passwords from Your Mac. Leave the
system's AutoFill providers off: the app's page-menu action must work without the old credential-provider route.
Keep all fixture data, recordings and build output in the task's temporary directory.

Focus a username or current-password field, choose Fill Password from Ardia's page menu, select the matching login
and authenticate. Record the empty form, selected origin/login, authentication, filled fields and the server's
acceptance of the exact submitted username and password. Do this in normal and Incognito tabs, after a fresh launch
and after switching tabs. A filled form or a script dispatch alone is not an authenticated login.

Refusal checks need unchanged fields: cancel authentication, navigate or reload the same URL during the attempt,
switch away and back, replace or hide a field, change its form or destination, focus a cross-origin frame, and use a
wrong host, port or HTTP origin. Stop Syncing, disable filling, Remove Passwords and Change Folder before dispatch
must invalidate the attempt; confirm a legitimate new attempt still works afterwards. Separately verify that vault
removal preserves an unrelated app Keychain item. Do not claim a dispatched WebKit call can be recalled: check its
original-document/field binding and count success only after the DOM acknowledgement.

Use the existing sync-logins suites for storage, bounds and transition invariants, through
`scripts/agent/run --check` on the Mac with `LIBDISPATCH_COOPERATIVE_POOL_STRICT=1`. Follow the whole-suite and
repeat guidance above when those paths change. Screens and native input belong in the real app, not a replacement
picker or mocked fill sink. Record short action-only clips and decode them before reporting; align video timestamps
from the visible events, not input-dispatch logs alone. State the exact commit/build and which configurations passed,
failed or were not run. Simulator Face ID and Keychain checks do not prove hardware ACLs or signed-device behavior.

## The Mac app (GPUI)

The Mac app's tests are written in Rust. `scripts/gpui-checks.sh` runs the Rust checks locally, and
`scripts/check-fast.sh` runs the quick subset (`.agents/guides/gpui-checks.md`). View tests render
without a window (`ARDIA_SHOTS=<dir> cargo test -p ardia-ui --test shots`; on Linux add `--features gpui_platform/x11` and
`FONTCONFIG_FILE=third_party/gpui/gpui_linux/src/linux/test-fonts.conf`, or no text is drawn), the configuration matrix runs every layout
and mode (`scripts/agent/config-matrix`), and a hidden instance is driven through its control socket
(`spec/control-socket.md`; `ARDIA_TEST_INPUT=1` for real mouse and keys) and CDP for pages. The React Native Mac app's
harnesses (`apps/browser/scripts/*-test.mjs`, the ArdiaCore acceptance run) were deleted with it; git history keeps
them.

### Desktop state benchmarks and models

Measure history writes through `BrowserStore::dispatch_at` with earlier snapshots alive. Timing only
`History::record_visit` on an unshared value hides the copy cost of a real title update. Alternate the
same test binary source on the base and candidate builds, with one timing run at a time.

```sh
ARDIA_RUNTIME_BENCH=1 scripts/agent/run --local -- cargo test --release -p ardia-state --test hot_path_scale bench_history_store_snapshots -- --nocapture
ARDIA_RUNTIME_BENCH=1 scripts/agent/run --local -- cargo test --release -p ardia-state --test tab_membership tab_membership_scale -- --nocapture
z3 crates/ardia-state/tests/previously_active.smt2
z3 crates/ardia-ui/tests/store_link.smt2
z3 crates/ardia-app/tests/renderer_sleep.smt2
z3 crates/ardia-theme/tests/control_corners.smt2
z3 crates/ardia-ui/tests/suggestion_layout.smt2
z3 crates/ardia-ui/tests/chrome_layout.smt2
```

The three desktop geometry models should print one, two and five `unsat` results respectively.
They check bounded control corners, Split View row capacity for integral label heights from 0 to
255 points, query and result columns after snapping, Downloads pointer clearance, the bookmark
overflow gap, horizontal dock placement, sidebar and page corner alignment, and Page Unresponsive action placement in panes at least
22 logical points tall before pixel rounding. Keep the model dimensions in sync with the Rust helpers.
Run the corresponding GPUI tests when changing rendering, focus or input behavior. These models
do not verify the renderer.

The Rust suite checks five-step history traces against an ordered map and bounded tab-close sequences
against the list-based selection rule. Z3 should return `unsat` for the separate model of candidate ranking.
It checks pairwise equivalence and associativity for arbitrary timestamps. Candidate filtering, window order
and special cases such as splits stay covered by the Rust tests.

The store link model should return `unsat` twice. While the receiver is live, each pending batch has
exactly one wake being sent, queued or received. Merging preserves the latest snapshot by revision,
including ties, and combines topics and progress flags independently of grouping. The Rust tests
exercise ID ordering, snapshot release, reentrant delivery and receiver shutdown.

The renderer sleep model should return `unsat` twice. It checks the four-request budget, that
fast follow-ups require progress and a backlog, and that a retry keeps its place between tabs
already waiting and later arrivals. The Rust lifecycle tests exercise real planning with a
mock engine. Measure group duplication with both idle and loaded sources. Count actual Chromium
processes, confirm only the selected copy opens, and measure its first paint separately.

Chromium reports each task group's process footprint on every task in that group. The legacy
`perf_memory.total_mb` adds task rows, so shared renderers can inflate the total. Use the native
benchmark's process tree footprint for before-and-after memory measurements.

## Test instances

Launch the Mac app hidden with `open -g -n --env ARDIA_BACKGROUND=1 --env ARDIA_DATA_DIR=<dir> <app>`, or a script
with `launch(app, { instance, test, trace, switches })` in `scripts/lib/instance.mjs`. `ARDIA_BACKGROUND=1` and a
scratch `ARDIA_DATA_DIR` make an instance a test instance; `ARDIA_INSTANCE`, `ARDIA_TEST` and `ARDIA_TRACE` carry the
rest. Drive the running GPUI app through its control socket (`spec/control-socket.md`, with `ARDIA_TEST_INPUT=1` for
real mouse and keyboard input) and pages through CDP. See `.agents/guides/verification.md` for hidden-instance capture
and filming rules, and `.agents/guides/conventions.md` › Environment variables for the full variable list.

- **CDP and the profile gate.** CDP (`--remote-allow-origins=*`), argv and `chromiumSwitches` reach Chrome only on its
  mock keychain (a scratch `ARDIA_DATA_DIR`, or an ad hoc build). A team-signed build on its real data dir ignores
  them, and its browser process removes every switch that would open the profile to outside control, however it's
  spelled, at startup and again once `chrome://flags` have become switches, and unsets `SSLKEYLOGFILE`
  (`ac_main_delegate.cc` `kSwitchesThatOpenTheProfile`; `--trace profileGate` logs the parsed and gated command lines
  both times, `--test applyProfileGate` applies the gate on the mock keychain too).
- **The debugging port keeps the profile loaded.** Ardia adds `--no-startup-window` on macOS, Windows and Linux. With
  `--remote-debugging-port` or `--remote-debugging-pipe` as well, Chromium holds the browser process and the last used
  profile for the whole run (`chrome_devtools_manager_delegate.cc`, `kRemoteDebugging`), which a person's Ardia doesn't
  do. Such an instance proves nothing about a profile unloading, its extension processes ending or Ardia staying open:
  60 of 60 tries for #13319 passed that way and had to be withdrawn. Test those without either switch, through the
  control socket and real input, and watch the profile in Chromium's own log
  (`--enable-logging=stderr --vmodule=profile_manager=1`, `Unloading profile`). If no try logs an unload, report "no
  unload seen", not a pass.
- **`reauth=granted`** (engine `ac_reauth.cc`) grants macOS re-auth requests in background mode (otherwise refused,
  each reported as `reauth.requested`). Like every `ARDIA_TEST` key it counts only in a build that isn't signed for
  distribution, on a scratch data dir and Chrome's mock keychain, so it can never reveal what the real "Ardia Safe
  Storage" key encrypts; a Developer ID build refuses every request in background mode.
- **`contextMenu`**: context menus go to the host instead of the screen; the menu is written to
  `<data dir>/context-menu.json`, the pick read from `context-menu.json.pick` runs on the model that owns it, logged as
  `[ardiacore-menu]` in the system log.
- **`applePasswordsPanel`** (macOS system Passwords panel test hook): background mode only logs
  `[ardiacore] system passwords panel (background mode, not shown)` for the key and Edit › AutoFill › Passwords…; with
  this key it sends AppKit's `_handleInsertFromPasswordsCommand:` for real and logs the first responder, the target and
  whether AppKit took it (`log show --predicate 'eventMessage CONTAINS "system passwords panel"'`). Apple's panel
  belongs to another process and can show on screen, so use it only with the screen locked or the owner's OK. After a
  send it logs `held=1`: AppKit's own show-or-hide pass is held for 1.5 s, since its delayed dismiss used to cancel a
  panel still opening. A pass skipped meanwhile runs once when the hold ends (`hold ended, replaying …`), and the hold
  ends at once if the send is refused or focus leaves the page (`hold ended early`). It then compares the Passwords
  panel windows on screen with those there before the send, at 0.6 s and again at 1.5 s, and logs `seen`, `missing`
  (reported as `noPanel`, which opens nothing in Ardia) or `unchecked` (another app's window names were hidden). Every
  refusal logs `refused reason=<reason> via=<badge|menu> field=<username|password|code|other>`.
- **`systemPanelRace`**: right after sending the Passwords command, runs AppKit's
  `_showOrHideAutoFillForCurrentTextInputContextIfAppropriate` at once, while Ardia is still active: the ordering that
  lost the panel before the hold. Use it with a visible instance to check the panel still shows.
- **`allowOcclusion`**: macOS posts no occlusion change for a window a band below normal, so minimizing and
  deminiaturizing post one for it (the page goes hidden as in a user's minimized window).
- **The `ardia` command** (`cliHome`, `cliBinDir`, `cliUrl` (`file://` works), test `cliInstallScript`, test
  `bundledPlugins`): on macOS a test instance links built-in plugins' programs only into `cliBinDir`, takes its program
  registry from the bundled manifests' `claim`s, and adopts an old install only from `cliHome`, so it never touches the
  real home; give it the plugin folder with `ARDIA_TEST bundledPlugins=<dir>`
  (`scripts/release/official-plugins.py bundle <dir>` for the pinned ones, or `plugins/cli/build.sh <dir>` in
  ardia-browser/plugins for a local one), since a Debug build bundles none. On Linux a test instance installs or
  upgrades only with the first two set. Its `--remote-debugging-port` makes the "Let the ardia command control Ardia"
  setting stand aside; test that setting in an instance launched without one.

`ARDIA_BACKGROUND=1` changes:
- **Activation and windows:** the process never steals focus or activates; windows stay behind every other app's
  windows, full screen is acted out without creating a Space (`crates/ardia-app/src/acted_full_screen.rs`), PiP windows
  stay hidden and click-through, and file panels/context menus never show on screen.
- **Media:** `--mute-audio`, `--use-fake-device-for-media-stream` with the microphone kept on a fake input
  (`ac_fake_media.mm`), and `--disable-modal-animations` (a locked screen never ends a dialog's close animation).
- **Other:** macOS re-auth prompts never show unless `ARDIA_TEST` `reauth=granted` in an eligible build. Nothing
  system-wide changes: default browser, scheme/file-type setters, Add to Dock and Launch at Login are no-ops
  (`chromium-background-instance-no-default-handlers.patch`).

A scratch `ARDIA_DATA_DIR` holds Chrome's user data and the app's documents, its defaults, keychain items and
Sparkle state; Chrome gets `--use-mock-keychain`; update checks are off without `updateFeed`; a Release build's
telemetry is tagged `test`, and the release-notes page stays closed unless `releaseNotes`.

## Hover never moves anything

Hover controls in the sidebar, tab strip and toolbar must never shift sibling layout when revealed.
The static check in `scripts/gpui-invariants.test.mjs` only checks that horizontal `flex_none` rows in
`crates/ardia-ui/src/sidebar` and `crates/ardia-ui/src/content` set a width constraint (`w`, `w_full`, `max_w`) or clip
horizontal overflow (`overflow_hidden`, `overflow_x_hidden`, `overflow_x_scroll`); it does not inspect hover children
or whether hover-revealed controls reserve space. Verify actual hover layout stability separately with `crates/ardia-ui`
view tests (measuring sibling bounds hovered vs. unhovered) or real before/after hover captures (`verify-ui`).

## Core test suites

High-value regression tests guard data loss, privacy, security boundaries and state/sync invariants:

| Suite | Covers |
| --- | --- |
| `crates/ardia-state/tests/integration/session_compat.rs`, `crates/ardia-state/tests/integration/react_native_rollback.rs`, `crates/ardia-state/tests/integration/state_invariants.rs` | Session persistence, v11 rollback compatibility, store invariants, tabs, groups, splits and pinned-tab lifecycle |
| `crates/ardia-state/tests/integration/sync_parity.rs`, `crates/ardia-app/src/sync_engine/pinned_tests.rs`, `packages/sync` | Concurrent pinned-tab sync convergence, wire interop and vault encryption (`packages/sync/sync.md`) |
| `crates/ardia-telemetry` | Consent-gated metrics with zero URLs, titles or free text |
| `apps/browser/src/boundaries.test.mjs` | Untrusted-input boundary table (`apps/browser/src/boundaries.json`) |
| `crates/ardia-omnibox/tests/safety_corpus.rs` | Shared hostile inputs (`scripts/security/security-testing.md`) against addresses from outside the app and file names |
| `apps/browser/src/conventions.test.mjs`, `scripts/gpui-invariants.test.mjs` | Repository-wide conventions, agent-doc path check, dated skips and GPUI/Rust static invariants |
| `crates/ardia-omnibox` (`tests/old_app_cases.json` holds the old app's cases) | URL fixup, IDN homograph protection, tracking-parameter stripping and omnibox suggestion ranking |
| `extras/raycast-ardia` | AppleScript quoting and profile matching |

Every `cargo nextest run` in a workflow passes `--profile ci` from the root `.config/nextest.toml` (jobs in
`packages/core-rs` add `--config-file ../../.config/nextest.toml`). That profile reports a test after each 60 s,
kills it after five periods, and stops the whole run at `global-timeout`, so a hang fails the step with the test's
name instead of cancelling the job at `timeout-minutes`, where GitHub drops the log. `scripts/ci/nextest-timeouts.test.mjs`
checks every workflow nextest run for the profile, the config in its sparse checkout and path filters, and a run
deadline at least 15 minutes under the job limit. GPUI shards write their own config in `scripts/ci/gpui-tests.py`.

## Promises: the tests that guard closed bugs

`scripts/ci/promises.lock` holds each regression test that guards a closed bug to what it was when the bug closed.
One tab-separated line per promise: the closed issue, a hash, the test file and the test's name (its describe path,
`outer › inner`, when the name alone isn't unique in the file; a name is found with its whitespace changed too). The
hash covers the test's source, a Swift test's attributes, and the head of every block it sits in: a loop and the
list it walks, a `describe.skip`, an `if` around it, a Swift `@Suite(.disabled())`. Also covered: a guard in front of the test
(`if (…) test(…)`), a suite's options (`describe("…", { skip: true }, …)`) and a Swift `#if` around it. Not
covered: data a test reads from outside those (a table defined above the loop), `before`/`beforeEach` hooks and
other setup, and the code that runs before a test registers (a `try` around it); an edit there needs no `--update`,
so a reviewer reads those changes by eye. Whitespace, comments, trailing commas and quote style don't
count, so reformatting is free; semicolons do, and a line break after `return`, `break`, `continue` or `throw`
counts as one. node:test `test(…)` and `it(…)` in JavaScript, TypeScript and TSX, XCTest `func test…` and Swift
Testing `@Test` functions can be locked.

`scripts/ci/promises.test.mjs` (the repository job, which runs on any test file change) fails when a locked test is
deleted, renamed or its body changes. To change one on purpose:

- the test still guards the bug: `node scripts/ci/promises.mjs --update <issue>` records the new hash, and the
  lock's diff shows the reviewer which promise moved;
- it moved or was renamed: fix its file or name in the lock, then `--update <issue>`;
- it no longer holds (the feature went): delete its line and say why in the pull request.

A fix for a bug adds its regression test with `node scripts/ci/promises.mjs --add <issue> <file> "<test name>"`
once the issue closes. `node scripts/ci/promises.mjs` checks the lock in about 0.2 s.

`spec/dia-parity.md` cites tests the same checked way: a code span holding the test file's repo path, or
`path#test name` for one test in it (Python `test_*.py` files by path only). `scripts/ci/parity-tests.test.mjs` fails when a cited file or test is gone or a
test file is named any other way (a bare name, outside a code span), and `node scripts/ci/parity-tests.mjs --list`
prints each row with its tests.

## GPUI CI

CI runs these checks on every PR, so running them locally before pushing is optional. When you have the
toolchain, `scripts/gpui-checks.sh --touched fmt lint clippy test` runs them for your Rust changes. Pass
`--crates all` for the complete local suite.

GPUI PR tests include changed crates and their workspace reverse dependents. Shared inputs such as
the workspace manifest, lockfile, vendored GPUI or workflow trigger the full suite. Formatting,
the pattern lint and Clippy run on each GPUI PR. The app bundle runs for packaging inputs. Linux and
Windows attached checks are skipped when every changed path is macOS-only.

**What a ready pull request runs.** Once it is ready for review, a change to shared code in `ardia-ui`, `ardia-engine`,
`ardia-webkit` or shared GPUI runs the native Mac tests and Mac lint, and one in `ardia-ui` also compiles and lints for
Windows. The `land` label adds the macOS bundle. A draft skips the Mac and Windows tests.

**Files another system compiles only for its tests.** A module or item behind `#[cfg(any(windows, test))]`, or reached through a
`#[path]` from one, also builds on the Mac, but only in the test build, where a function can lose its last caller while Linux
still uses it (#17221). `gpui-plan.py` follows those gates and runs Mac and Windows lint for the edited file's own crate on each
system that compiles it. Mac lint covers only `MACOS_CLIPPY_CRATES`. Every edit under `ardia-app`'s `updater` and
`updater_progress` is linted on each system that compiles it. A file compiled only for tests everywhere counts too; an inline
`#[cfg(test)]` module in a shared file doesn't, and is linted on Linux only. Name a folder `windows`, `linux` or `macos` only
when no other system builds it: `gpui-plan.test.py` fails otherwise. `BROWSER_WINDOW_SOURCES` exempts only paths named after
Windows. For a shared path named after Linux or macOS, change its rule in `platform_path` as well.

**Tests that depend on the Mac's file system.** A Mac ignores upper and lower case in file names and reaches its temporary
folder through a link, so a test can pass on Linux and fail there. A ready pull request that touches a crate in
`MACOS_FILESYSTEM_CRATES` (`scripts/ci/gpui-plan.py`: `ardia-app`, `ardia-fs`, `ardia-import-readers`, `ardia-profile`,
`ardia-sync`, `ardia-ui`) runs the native Mac tests, without Mac lint unless something else asks for it. Those include each
test in these crates whose own body makes a call in `FILESYSTEM_CALL` (`scripts/ci/gpui-tests.py`: links, `canonicalize`,
folder identity). Add a new helper's name there if a test reaches the file system through it. The list holds only crates
whose test binaries the Mac builds anyway. The link tests in `ardia-state` and `ardia-shell` would each need another binary,
so they run on Linux only.

Other shared code, such as `ardia-state`, and other portable tests still run on Linux only, so green CI doesn't prove them on
Windows or a Mac. Before asking for `land`, show
the new tests passing by name on Windows and on a Mac (`scripts/agent/run --ci --runner windows`, and a build Mac or
`--runner macos`), or write "Linux only" in the pull request.

**A failure with an open issue names it.** When a test in `scripts/ci/known-issues.json` fails or hangs, `gpui-tests.py` ends
with one line, `KNOWN ISSUE #<number>: <test> has failed before, see <link>`, and the job still fails. The root test runner
does the same for messages. `tests` holds Rust test function names and `output` holds text that only a failure prints, such as
a harness's `FAIL …` line. Read the issue before re-running: a listed test can also fail for a new reason. List only open
issues, and delete the entry in the pull request that closes one. `gpui-tests.test.py` fails when a listed test or message is
gone from the source.

**One failed test never hides another.** In `GPUI macOS (native)`, a failed harness or libtest chunk is noted, the rest
still runs, and the job ends with every failure, as the Linux shards do. A timeout, a build error or an interrupt stops
everything at once, and a test killed by that isn't listed as a failure.

**A CI script waits for its threads through futures, never `Thread.join`.** Up to Python 3.12 (Ubuntu 24.04's `python3`), a
Ctrl-C that lands in `Thread.join(timeout)` marks the running thread as ended ([python/cpython#90882](https://github.com/python/cpython/issues/90882)),
so later joins and Python's own exit skip it, and a thread that is still printing crashes the exit with `_enter_buffered_busy`
(#17946). In `gpui-tests.py`, start every worker through a `WorkerPool`: it holds back a Ctrl-C while a worker starts, then
stops children until every job has ended (#17986).

**What a label reruns.** Adding `land` or `full-ci` starts `gpui.yml` again, and `scripts/ci/gpui-reuse.mjs` skips each job
whose newest run on the same head passed. `GPUI crates` accepts that skip, and still compares the Mac report with the Linux
ones, from the earlier run if it has to. A job runs again when it failed, was cancelled or never ran, when its scope
isn't the one that run recorded (each `GPUI test scope` job puts a hash per job in a `GPUI job scopes` notice, since GitHub's API
doesn't return step summaries), when the pull request isn't based on main or its base changed
since, or when the earlier run started over 24 hours ago. The skipped job isn't tested against main as it is now, which the Land
gate never asked for; the push to main tests that. If the lookup fails, everything runs. "Re-run all jobs" always runs
everything. A job that reads a new `needs.plan.outputs` value needs it in `JOBS` in that script (`gpui-reuse.test.mjs` checks).

`kani.yml` and `linux-engine-fixtures.yml` follow the same rules through `scripts/ci/matrix-reuse.mjs`, which takes passed jobs
out of the matrix. Kani drops each job on its own. Fixture shards are dropped together or not at all, since which test runs in
which shard depends on the number of shards. A pull request that edits `engine/ardiacore-linux/` or the
`engine/ardiacore-desktop/` it shares with Windows, other than a `.md`, and can't be scoped to a few fixtures runs them all
at once: a fixture that slices the text of such a file breaks with it (#18667, #18697). Any other change that can't be scoped,
also elsewhere in `engine/`, waits for `land` or `full-ci`, which then runs them all.

`rust.yml` follows them through `scripts/ci/rust-reuse.mjs`. Its jobs pass nothing to each other, so each is kept or run again
on its own. The scope is what the path filter answered: without an answer, everything runs. The labels aren't part of it,
because they only decide whether the BoringSSL and Mac jobs start, not what those do (`rust-reuse.test.mjs` checks both).

The query, the scope notice and the fallback these scripts share with `windows-reuse.mjs` and `linux-reuse.mjs` are in `scripts/ci/check-reuse.mjs`.
In all six workflows a pull request runs the default branch's copy of these scripts, so changing them there can't skip its own
jobs, and a change to them takes effect once it is on main. A job that also needs the pull request's files checks the scripts
out into `default-branch/`, after it has planned. Each script names its workflow file in `workflowPath`: if a run with the same
workflow name comes from another file, nothing is reused. `workflow-contracts.test.mjs` checks both for every reuse script.

A push to main that touches `gpui.yml`'s paths tests everything that changed since main's last green `gpui.yml` run. A
newer push can replace a run that is still waiting; the next one covers its changes too. Without a green run to compare
with, it runs the full scope. Even `full-ci` and release
tags run only the platform-specific tests on Windows and the Mac; the complete suites run on Linux.
Release preflight requires a passing `gpui.yml` run for the commit being built, or, when gpui.yml skipped that commit
because it touches none of those paths, for the newest main commit before it with the same GPUI sources. That run may
have skipped Windows or the Mac.

For warm macOS and Windows test builds, `gpui-tests.py` uses the extra unification scope to select
`ardia-test-features`. Inspect the actual Cargo package flags and dev-dependencies before trimming
`UNIFY_CRATES`. For example, `ardia-sync` tests use `ardia-mobile-sync` for phone interoperability.

macOS lists the compiled test binaries directly. Linux shards list the archived binaries, and Windows lists the ones it just built.
All three run exact-name libtest chunks. macOS groups up to 24 tests per process, Linux and Windows up to four.
On macOS, keep tests that change process-wide state in `MACOS_ISOLATED_TESTS`. These and
`race_lab::` tests each get a fresh process. The `secret_service` and `bundle_script::` tests share
one serial lane across build batches. Focused macOS reports keep every test in each selected target
in the inventory so the coverage job catches any portable test missing from Linux.
The shard scheduler assigns heavier chunks first to the least loaded shard, accounting for serial tests. A sweep that runs for a minute holds one core while every other test finishes
around it. Split such a sweep into one test per case or part, with a test that proves the parts still cover every case (`config_matrix`,
`nested_fold` and `command_routes` show the pattern). Windows runs `race_lab::` chunks first and two at a time.
On the 16-vCPU Windows runner, `GPUI Windows (x64)` compiles the test binaries once and runs them from the same `target`
directory while Cargo is still compiling (`gpui-tests.py windows --in-place`, #18217), then prunes and saves the cache.
`windows-build` writes a `manifest.json` of their repo-relative paths and packs them into one zstd tar beside it, for a
`gpui-tests.py windows --archive ...` run in another checkout at the same path.
Linux, and Windows without `--in-place`, pack the built executables while Cargo runs doctests. Linux stages stripped copies as Cargo
reports linked test executables. The final archive list still comes from the selected tests, harnesses and shared
libraries. Both packing and doctests must finish before pruning the target or writing the manifest. Linux readers
unmount the disposable overlay during upload and check the unmount result before sticky disk post actions.
A process left running with a file open under `target` keeps that overlay busy, which fails these jobs. An agent run
(`scripts/agent/run --ci --runner ubuntu`) stops such processes itself and names them in a warning; still stop what your
script starts, an emulator for example (#17614).
With `--in-place`, each harness and the `gpui_windows` checks start as soon as Cargo links them, one at a time because they
share the desktop. Every other chunk waits until the last of them ends. With `--archive`, those chunks run first, then the
harnesses, then the `gpui_windows` checks (window icon, foreign window shade, window frame, taskbar icon, file dialogs, shadow knockout,
`GPUI_WINDOWS_CHECKS` in `gpui-tests.py`, each with its exact passing count) from the built lib test binary
whenever `gpui_windows` is tested. `verify-windows` then checks that every listed test passed exactly once. A chunk that takes five
seconds or more prints its test names.
The sweeps and waits in `WINDOWS_BESIDE_HARNESSES_WEIGHTS` start first, each in its own process (two at a time while Cargo
compiles), and keep running beside the harnesses, so the longest one no longer holds the harnesses up (#17417). List a slow test there only if it opens no window and
never reads the desktop, the foreground window or the clipboard.
Every test process `gpui-tests.py` starts prints `==> start <label>` (the chunk's test names, or the harness)
before it runs, and a heartbeat names each one still running every `GPUI_TESTS_HEARTBEAT` seconds (60). The
Linux shard, Windows and macOS test steps set `GPUI_TESTS_DEADLINE` well below their job's
`timeout-minutes`. The budget counts from the job's first step (`GPUI_TESTS_JOB_STARTED`, set by the shared
`job-clock` step), so setup time is included. Ordinary timeouts report `TIMEOUT ... hung in <test>`, the process tree
and captured output. Independent timers dump Python stacks and active children ten seconds after the deadline
and force exit 124 after thirty seconds, even if cleanup stalls. Windows test runs put Python in a kill-on-close
Job Object before creating children. Only Python owns its handle, so exiting also terminates surviving descendants.
The Windows step has its own 26-minute timeout covering shell setup and interpreter stalls.
nextest runs report slow tests by name and stop a test after five 60-second periods.
`gpui-tests.test.py` checks that each GPUI test step keeps its deadline at least 5 minutes under the job limit.
The planner compares the Windows and Linux crate sets for each run. In `focused` mode, Linux covers
all portable crates and Windows runs native tests, including `gpui_windows`. In `mixed` mode, Windows
also runs the full suite for the portable crates outside that run's Linux scope (`--portable-crates`).
In `all` mode, Windows covers every selected crate. In `none` mode the Windows runners skip the run.
The same split applies to doctests. Keep Cargo's package and feature flags identical to the library test
build, including packages added for cache compatibility. Narrowing the package list can change dependency
features and force a second build. When only some packages need doctests, `gpui-rustdoc.rs` forwards
just those packages to rustdoc. Cargo's explicit `--doc` can invoke rustdoc even for `doctest = false`.
Long Windows command lines can put `--test` inside an `@file`. Filter those invocations too. Keep rustdoc for
possible code blocks, included or generated docs, and sources outside the crate.
`GPUI Linux (x64) build` builds once, packs `gpui-linux-tests` and runs doctests. Full runs and scopes
containing `ardia-ui` use 8 `blacksmith-4vcpu-ubuntu-2404` shards, and scopes with `ardia-app` but not `ardia-ui` use 6.
Other scopes use one shard for one or two crates, then one per crate up to 8. Tests that mostly sleep on a real
timer (`LIBTEST_WAITING_TESTS`) are balanced apart from the rest and run in two extra lanes, so they never hold a CPU
worker. List a test there only when its time barely changes between runs and it has
no tight real-time budget (`class3_sync_cold_init` stays out, #10507). The planner tests fail when a new control event test
uses one of its fixed waits without being listed. The first shard reports doctests. The last runs the
attached harnesses after its libtests, because `attached_linux` checks focus as little as 20 ms after a change and busy
workers could make it flaky. That shard gets fewer libtests to make up for its longest harness. When a harness gets
slower, copy its `==> harness ... ended after` time into `LINUX_HARNESS_SECONDS` and into
`test_the_linux_harness_shard_ends_with_the_others_on_a_full_run`, which fails when `LINUX_WEIGHT_PER_HARNESS_SECOND`
no longer fits. Average that factor over several inventories: one added test reshuffles the shards by several seconds, so
a single run can't show which value is better (#18579). `GPUI Linux shards` verifies every
listed test passed exactly once across all reports.
`attached_linux` reads the X server over its own connection, and `engine.sync()` waits only for that one. Before it
reads what GPUI has just changed, wait for the new state with `host.pump_until`, or call `server_applies_gpuis_requests`
to check the state once (#18125). The lint rule `x11-sync-on-another-connection` rejects the plain `sync()`.
`LIBTEST_SINGLETON_WEIGHTS` counts about 20 per measured second, with a floor of 20, because ordinary chunks (1 or 2 per
test) come out near that. `LINUX_WEIGHT_PER_HARNESS_SECOND` is the same scale times the 4 workers, so change them
together. Waiting tests are balanced only against each other and keep their own scale of about 34. Use the median of
several runs. A test split into parts needs a prefix that covers every part: the rest fall back to an ordinary chunk
(#19060). When tuning the table, put specific names before broader prefixes. The log reports
elapsed time for the whole chunk. Split suspected outliers before attributing that time to one test.
The eleven macOS app harnesses share one Cargo target. Run one with
`cargo test --locked -p ardia-app --test macos_harnesses -- <name>`. Each invocation starts a separate
process on its own AppKit main thread. A harness that relaunches itself must pass its name to the child.
To repeat a flaky check without the rest, add `--only=<part of its name>`: `cargo test --locked -p ardia-app --test
macos_harnesses -- webkit_native --only=early_stop` or `cargo test --locked -p gpui_platform --test attached_macos --
--only=fades_a_material`. A name that matches nothing fails and lists the names. `webkit_native` can run only its last
checks this way: the ones written straight into `run()` build on each other. Write a new check as a function in its
`groups!` list, or in `checks!` for `attached_macos`. Without `ARDIA_WEBKIT_NATIVE_PART`, `webkit_native` runs every
part in one process. CI runs one process per part. Each run locks a numbered folder of its own (`own_folder`) for
`ARDIA_DATA_DIR` and `TMPDIR`, because WebKit's website data is kept per data folder and profile, and its site rules in the
temp folder. The number is reused, not a process ID, because WebKit never deletes the store it makes for each new folder. The job takes as long as its slowest part (`==> harness webkit_native <part> ended
after`), so put a slow new check in the shortest one.
As Cargo reports linked executables, finish `attached_macos` before starting any test lanes. During the
build, up to two workers draw from the same weighted libtest queue used after Cargo exits. Up to three
harness lanes run alongside them, and the WebKit lanes, which mostly wait on pages, run in a pool of their own. Both engine harnesses stream after the attached barrier. Each runs in
its own process. `framework_load` never starts Chromium and `appkit_main_thread` orders its background
window behind other windows with activation prohibited. Move any future foreground checks to the serial lane.
Duplicate Cargo messages must never schedule a second run. Run `webkit_tab_stores`, each `webkit_native` part
(`ARDIA_WEBKIT_NATIVE_PART` selects `pages`, `last`, `videos` or `framed-videos`) and
each `scale` part (`ARDIA_SCALE_PART` selects owner with 4x, auto-hiding sidebar or tabs on top)
in separate lanes alongside libtest and one sequential lane for the remaining foreground harnesses.
Reserve one core per foreground lane including WebKit, with at least one libtest worker.
Harness logs are buffered by lane, so their print order does not show when processes started.
macOS Clippy runs in its own scoped `GPUI lint (macOS)` job (`macos-lint`) on `blacksmith-6vcpu-macos-27`, cached under
`gpui-macos-clippy-v3` so the shared native test cache stays lean. Add a harness to a parallel lane only when it uses
its own scratch dir and port and never takes key focus. The GPUI crates
job checks the inventories against the passing reports. Tests already marked ignored are counted
separately. `GPUI Linux (x64) build` runs on `blacksmith-16vcpu-ubuntu-2404`. Both lint jobs use
`blacksmith-4vcpu-ubuntu-2404` and `GPUI lint (Windows)` cross-compiles with `cargo-xwin`.
`GPUI Windows (x64)` builds and tests on
`blacksmith-16vcpu-windows-2025` with Blacksmith's per-commit cache (`scripts/agent/run --runner windows` uses `blacksmith-8vcpu-windows-2025`). `GPUI macOS (native)` and `XCFramework and Swift package` run on `blacksmith-12vcpu-macos-27`, `GPUI macOS bundle` and `iPhone UI tests` on `blacksmith-6vcpu-macos-27`.
`GPUI macOS (native)` and the Windows test build skip draft pull requests unless labelled `full-ci` or `land`. Marking a
draft ready for review runs them, and the Land gate refuses a draft. `GPUI macOS bundle` runs on a pull request, draft or
ready, only with `land` or `full-ci`, and on every `main` push that touches packaging inputs and every release tag. The Agent check workflow reads the macOS cache for
its Xcode version.

`windows.yml` splits `scripts/windows/installer-check.ps1` into shards `1` to `7`; without `-Shard` it runs everything.
Give a new slow check a shard, and keep the jobs about equally long ([CI runners](ci-runners.md)). A release runs them on
the installer it ships.

`crates/ardia-engine/tests/kept_panels.mm` opens real windows and file panels, because AppKit only drops a sheet that is really
on screen. It runs on CI and is skipped elsewhere: set `ARDIA_TEST_DESKTOP=1` on a Mac nobody is using to run it.
CI's native macOS tests share one login session, so a harness that enters full screen moves every other one to another
Space. A native test whose code reads `onActiveSpace` uses a window class with its own `isOnActiveSpace` (#18242).
The full screen cases of the `webkit_exit_teardown` harness follow the same rule. They close a page at each moment of WebKit's
own full screen, one child process per moment, because a failure there is a crash inside WebKit. macOS refuses full screen
while another window in the session is entering it, so a test asks again until it is there (#18300).
