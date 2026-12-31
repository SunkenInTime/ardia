# CI runners

Short jobs run on GitHub, heavy jobs run on Blacksmith. GitHub's runners are free for this public repository, but every
pull request, bot, release and agent run in the org shares one cap on jobs at once, and only five of them can be Macs.
Blacksmith has no cap. So a job that compiles, runs a test suite or takes much over a minute goes on Blacksmith, even
when GitHub's machine would be free and just as fast. Speed comes before cost.

On 2026-12-22 heavy jobs filled GitHub's cap: seven-second gates waited three minutes at the median and 22 at worst,
and `GPUI lint (macOS)` waited up to 30 minutes for a five-minute run. Compare queue time plus run time, never run
time alone, before moving a job to GitHub.

Still on GitHub on purpose: every vouch gate and the manual merge check (untrusted code starts no paid job, and the landing
rules pin their machine), signing and notarizing, native Windows Arm64 verification, and the release's packaging, signing
and test jobs in `_os-macos.yml`, `_os-linux.yml` and `_os-windows.yml`, except the Intel launch check and
`_os-linux.yml` `package`, which holds no secrets (#20197).

`root-tests` in `ci.yml` moved to Blacksmith (#20117), because its ten GitHub jobs queued for up to 464 seconds and held up
the gates. `crash-report-test.test.mjs` needs a network namespace with only loopback, and Blacksmith's kernel adds `tunl0`,
`gre0`, `sit0` and other fallback tunnel devices to every new one. The job sets `net.core.fb_tunnels_only_for_init_net=2`
before the tests, which leaves only loopback. It keeps `ARDIA_REQUIRE_CRASH_FIXTURES=1`, so a missing namespace fails the
job instead of skipping the test.

`ci.yml` replaced `gpui.yml`, `linux.yml`, `windows.yml`, `rust.yml`, `checks.yml`, `conventions.yml`, `macos-scripts.yml`,
`linux-engine-fixtures.yml` and `mobile-core.yml` on 2026-12-29. Its `gate` job picks the lanes with `scripts/ci/plan.mjs`, and
the desktop and phone lanes are the reusable `_os-macos.yml`, `_os-linux.yml`, `_os-windows.yml` and `_mobile.yml`. The two
runner tables list the jobs that run today. Where the text around them names a workflow or job that no longer exists, it
records why a choice was made and what it measured then.

GitHub's five Macs are left to these jobs:
- `agent-check.yml` runs that ask for `--runner macos-26` or `--runner macos-15`. Only these need that macOS version, so
  they wait for a free Mac.
- `_os-macos.yml` `sign`, which holds the signing keys, and a release's `test (arm64)`, whose invariants read the app's windows
  through Accessibility. macOS withholds that on Blacksmith's Macs because their screen is locked (#16308).
- `release.yml` `perf-gate`, and `release-plugins.yml` `build-macos`, `sign-macos` and `package-macos`. `perf-gate` waits only
  for the `macos` lane, so it can run while `linux` and `windows` are still going (#20206).
- `release-mobile.yml` `release` and `upload`, and `engine-pgo.yml` `train` for Mac engines.
- `_os-macos.yml` `test` in CI, when a change touches keyboard or activation code in Ardia's Mac windows (#18152) or has the
  `full-ci` label. Its tests ask macOS which window has the keyboard. Blacksmith's Macs have a locked screen, so no window has
  it there. The free Linux `gate` decides first with `scripts/ci/mac-keyboard-needed.mjs`: any change to a file in its `WHOLE`
  list needs the Mac. In a `KEYBOARD_LINES` file, a changed line needs it only when it matches the `KEYBOARD` pattern, or when
  the function around it has a line that matches `MOVES_KEYBOARD`. Other activation code doesn't count: flipping
  `if needs_activation` in `crates/app/src/pip_activation/macos.rs` starts the macOS lane without these tests. Add the
  `full-ci` label when the gate misses a change that matters here. `build` compiles
  `question_keeps_keyboard` and `appkit_main_thread` on Blacksmith and hands them over as the run's `appkit-tests` artifact, so
  the GitHub Mac only runs them (#19579). Keep Cargo and Metal off that job.

## When a release needs the machines

GitHub starts waiting jobs oldest first and has no priorities. `scripts/dev/agent/ci-lane release --minutes 90 --reason "nightly 2"`
holds CI for a release, and `scripts/dev/agent/ci-lane normal` gives it back. A hold always ends by itself, after four hours at
most. `scripts/release/nightly.mjs` does both for the builds it starts. `scripts/dev/agent/run` waits for it before a CI run; the release's own runs set `ARDIA_CI_LANE=release`. Pull request
workflows don't obey it yet (#13659).
Start any other workflow by hand with `scripts/dev/agent/start-workflow <workflow>.yml --ref <branch>`, which waits for the
hold and then runs `gh workflow run` with the same arguments (#18780). Plain `gh workflow run` skips the hold, so only a
release's own workflows (`release.yml`, `arch.yml`, `deploy.yml`, `release-mobile.yml`) are started with it. Before you
re-run a workflow by hand, look at `scripts/dev/agent/ci-lane show`. The switch is a file on the `ci-lane` branch, read through git, so it costs no API quota.

## GitHub runners (short jobs)

| Label | Machine | Used for |
| - | - | - |
| `ubuntu-24.04` | 4 vCPU, 16 GB | `ci.yml` `gate`, `rust-verify` and `deny`, every `pr-gate.yml` job (the Land gate, vouch, CLA, stale), `maintenance.yml` `shepherd`, `prune`, `name-frames`, `advisories` and `merged`, the short jobs of the engine workflows and `verify-formal.yml`, `deploy.yml` `changes` and `telemetry`, the `deploy` job of the site and the bot, `_os-macos.yml` `ubo-seed`, `_os-linux.yml` `sign` and a release's `test (x64)`, `_os-windows.yml` `sign`, `release.yml` `publish`, `release-plugins.yml` `validate`, `build` (x64) and `publish`, every `release-mobile.yml` job but `release` and `upload`, `scripts/dev/agent/run --runner ubuntu-24.04` |
| `ubuntu-24.04-arm` | Native arm64 | `_os-linux.yml` a release's `test (arm64)`, `release-plugins.yml` `build` (arm64), `engine-pgo.yml` `train` for Linux arm64, `scripts/dev/agent/run --runner ubuntu-24.04-arm` |
| `xcode-27` | Apple silicon | `release-mobile.yml` `release` archives, signs and exports the iPhone app with the same Xcode pin as `_mobile.yml` (#19426) |
| `macos-26` | M1, 3 vCPU, 7 GB | `_os-macos.yml` `sign` (signing, notarization, packaging and the appcast) and `test (arm64)` (a release's launch, Sparkle and invariant checks; in CI only the keyboard tests, when a change needs them), `release.yml` `perf-gate`, `release-plugins.yml` `build-macos`, `sign-macos` and `package-macos`, `release-mobile.yml` `upload` (App Store Connect TestFlight `.ipa` upload via `xcrun altool`), `engine-pgo.yml` `train` for Mac engines, `maintenance.yml` `warm-appkit-cache` and `update-cua-driver`, `scripts/dev/agent/run --runner macos-26` on CI |
| `macos-15` | M1, 3 vCPU, 7 GB | only `scripts/dev/agent/run --runner macos-15`, by hand, to try something on the oldest macOS GitHub still has (Ardia supports 14 and later); no Cargo cache |
| `windows-latest` | 4 vCPU, 16 GB | `_os-windows.yml` `signpath` (x64), `engine.yml` `win-shell`, `engine-pgo.yml` `train` for Windows x64, `maintenance.yml` `film`, `scripts/dev/agent/run --runner windows-latest` (commands that need the desktop, such as `film-flow`) |
| `windows-2025` | 4 vCPU, 16 GB | `_os-windows.yml` `package` and a release's `test (x64)` shards, `release-plugins.yml` `build-windows` (x64) |
| `windows-11-arm` | 4 vCPU, 16 GB | `_os-windows.yml` `test (arm64)` (the native check of the binaries `build (arm64)` cross-compiled) and `signpath` (arm64), `release-plugins.yml` `build-windows` (arm64), `engine-pgo.yml` `train` for Windows arm64, `scripts/dev/agent/run --runner windows-arm` |

Linux jobs pin `ubuntu-24.04`, the release Blacksmith's `ubuntu-2404` image mirrors. `ubuntu-latest` is Ubuntu
26.04 now, whose system binaries link libraries the Linux packaging tests don't map (`libselinux.so.1`,
`libsystemd.so.0`). `ubuntu-latest` and `macos-15` stay allowed for a job that has been checked on them.

In `gpui.yml`, the scope job plans crates with `plan.py`, which parses the workspace `Cargo.toml` manifests
directly via Python's `tomllib` so `plan` does not install the pinned Rust toolchain. On pushes and pull requests
that change `crates/`, `scripts/ci/gpui-*` or `gpui.yml`, `GPUI planner tests` runs `test-runner.test.py` on
`ubuntu-24.04` alongside the builds. `GPUI crates` checks its result against the scope job's `run_planner_tests` output.
The test suite's Cargo cache probe builds an offline scratch workspace under the runner's temporary directory with the
runner's default Cargo.

Android's Gradle runs use the runner's core count (no fixed `--max-workers`). The Android jobs check each pinned
SDK package's metadata and a required file, installing missing components while the dependency caches restore and
waiting for completion before Phonon and Gradle.
Jobs that moved from bigger Blacksmith machines have longer `timeout-minutes` to match.
The `linux.yml` build jobs run `scripts/ci/free-disk.sh` first, which deletes unused toolchains only when `/` has
under 40 GB free (the image had 88 GB in December 2026). The GPUI macOS jobs stay on Blacksmith: on `macos-26`'s
three cores a cold run took 67 minutes, and the org's Team plan runs at most 5 GitHub macOS jobs at once. On
runners with fewer than 6 cores `test-runner.py` builds the test binaries before Clippy instead of beside it, and
`GPUI_TESTS_COMMAND_TIMEOUT` overrides its 40-minute limit per command.

## Blacksmith allowlist (paid)

| Label | Jobs |
| - | - |
| `blacksmith-32vcpu-ubuntu-2404` | `engine-android.yml` `chromium` (full Android Chromium build) |
| `blacksmith-16vcpu-ubuntu-2404` | `ci.yml` `rust-build` (compiles and packs the workspace tests, runs the doctests) and `rust-lint` (formatting, Clippy and `core-smoke.sh`), which run side by side on pull requests and on `main` when the planner's `rust` output is true (#20092), `_os-linux.yml` `build (x64)`, `_mobile.yml` `android` (with an empty Cargo cache it ended after 450 s on 4 vCPUs, 301 s on 8 and 216 s on 16, #16357), `release.yml` `generalized-tests`, `engine.yml` `pr-tree`, `main-tree` and `pack-linux`, `engine-seed.yml` `tree-1` to `tree-3`, `engine-pgo.yml` `build` for Linux and Windows x64 |
| `blacksmith-16vcpu-ubuntu-2404-arm` | `_os-linux.yml` `build (arm64)`: releases, `main`, `full-ci` and pull requests whose paths name arm64 |
| `blacksmith-8vcpu-ubuntu-2404` | `ci.yml` `checks` (parallel lanes, 112 to 123 s on `main` against 291 to 324 s one by one on 4 vCPUs, #20093), `root-tests` (four shards, #20117) and the Linux x64 `cli` jobs (`unit` and `live`), `_os-linux.yml` `fixtures` (the engine fixtures, beside the build, #20078), `package (x64)` in a release (#20197) and `test (x64)` in CI, `scripts/dev/agent/run --ci` (the default runner) and `--runner ubuntu` |
| `blacksmith-8vcpu-ubuntu-2404-arm` | `_os-linux.yml` `package (arm64)` in a release (#20197) and `test (arm64)` in CI, and the Linux arm64 `cli` job in `ci.yml` (`all`) |
| `blacksmith-4vcpu-ubuntu-2404` | `ci.yml` `rust-tests` (12 shards, #20153) and `web`, `deploy.yml` `docs` and `dashboard`, the `build` job of the site and the bot, `verify-formal.yml` `prove` and `trust-gate`, `engine.yml` `keepalive` (sticky-disk mount without repo checkout), and the scheduled runs of `maintenance.yml` `compare` and `expiry` |
| `blacksmith-8vcpu-windows-2025` | `_os-windows.yml` `test (x64)` in CI (assembles the built app and smoke tests it) |
| `blacksmith-16vcpu-windows-2025` | `_os-windows.yml` `build` (x64, and arm64 cross-compiled) and, beside the build in CI only, `clippy` (x64, #20147) and `check`, which runs the x64 native tests, signature checks and engine input test (#20091), `scripts/dev/agent/run --runner windows` |
| `blacksmith-12vcpu-macos-27` | `_os-macos.yml` `build` (native tests in CI, the unsigned archives of a release) and `clippy` (CI only, #20183), `_mobile.yml` `ios` and `ios-ui` (#20184), `engine.yml` `pr-mac` and `main-mac` (kept off the contended 6-vCPU Mac pool, #16256) and `pack-mac`, `engine-seed.yml` `mac-1` to `mac-4`, `engine-pgo.yml` `build` for macOS and Windows arm64 (they need the Apple Silicon engine builder), `scripts/dev/agent/run --runner macos` |
| `blacksmith-6vcpu-macos-26` | the three macOS `cli` jobs in `ci.yml` (`unit`, `live` and `parity`) and `_os-macos.yml` `scripts` (two shards of the Mac-only root tests, CI only, #20212) |
| `blacksmith-6vcpu-macos-27` | `_os-macos.yml` `test (x64)` (Rosetta 2 Intel release launch check: on free `macos-26` the `x86_64` app hangs past 180 s with an empty `app.out.log` and an orphaned `Ardia` process, #10622, #19937) |

Keep arm64 deltas parallel with smoke and invariant checks. Serial `BinaryDelta` on `macos-26` previously
delayed both by 18–30 minutes (#11803). Update smoke and publication still require the verified feed.

The GPUI Linux jobs moved back to Blacksmith for pull request wall-clock time (#8732). On `ubuntu-24.04` the two
`GPUI Linux (x64)` shards each compiled every test binary (6m 47s apiece) and `GPUI lint (Linux)` took 10.3 minutes
with no cache hit, because GitHub's cache budget was full and read-only. `GPUI Linux (x64) build` now compiles the
test binaries once on a 16-vCPU Blacksmith runner with a sticky disk and fans shards out to 4-vCPU Blacksmith
runners, while `lint` and `windows-lint` run on 4-vCPU Blacksmith runners with sticky disks; all link with mold
(`use_mold` in `rust-env`, which installs it with the dev packages) and keep their caches on Blacksmith instead of
GitHub's repository cache. `linux.yml` links through `cargo-zigbuild`'s zig, so it keeps lld.

`linux.yml` `gpui-verify`, `gpui-verify-arm64` and `gpui-install` run on Blacksmith (#16255): on GitHub's 4 vCPUs
they took 77–223 seconds after the build and decided the workflow's wall clock. Their `actions/cache` entries live in
Blacksmith's cache and only `main` saves them, so the first runs after a key change are cold: 245 seconds for a full x64 run,
with about 60 of them in each display smoke's packages and uBlock Origin seed. The versioned release jobs on GitHub's runners
don't see those entries. `release-rpm-install` saves none of its own, so it downloads its packages. The x64 build stays on
8 vCPUs: 16 built the same commit in 82 seconds against 72. `Linux GPUI scripts` stays on `ubuntu-24.04` because it runs
beside the build and ends before verification does.

`gpui-verify`, `gpui-install` and `gpui-verify-arm64` start with their build instead of after it (#17254, #17374): each sets
itself up while the app compiles, then waits for the upload. The wait polls the artifact service, as `windows.yml` does, so it
spends no REST budget, and a failed build uploads a marker that ends it at once. The x64 checks have 4 vCPUs, at half the
8-vCPU rate, because they are paid for while they wait. On a run that records what the main thread
waits on, `gpui-verify` does so right after its smoke test, and the login password and location checks run in `gpui-reauth` on
free `ubuntu-24.04` runners. Don't run them beside the recorder: a busy machine makes threads late, and late threads are part of
what it lists. The recorder itself took 108 seconds on a free runner, so it stays on Blacksmith. Every unversioned arm64 build, `full-ci` included, runs the compiler frontend
on 8 threads (`scripts/build/linux/rustc-threads.sh`): `ui` and `app` compile one after the other and each spent about 55
seconds there on one thread, so more vCPUs alone didn't help. The wrapper sets `RUSTC_BOOTSTRAP` itself, because exporting it
recompiles every dependency. Releases and x64 keep the stable single-threaded frontend. `full-ci` builds
without it took 183 to 199 seconds against 95 for the fast build (#17449).

`deploy.yml` builds the docs and dashboard on the runner, in the same pinned Alpine image production uses, and sends
Hexclave a Dockerfile and one `app.tar` (#16292). Hexclave's own builder has one worker and a slow disk: there copying the
dashboard's 48,000 `node_modules` files took 35 seconds. Keep `RUN` out
of each Dockerfile's last stage, and the deploy key out of the build step (`scripts/ci/infra-deploy.test.mjs`).

`linux.yml` and `windows.yml` build the x64 app, package it and smoke test it on `main`, on a release, on a pull
request labelled `full-ci`, and on a ready-for-review pull request whose diff touches a packaging, platform, engine or dependency path
(each `identity` job's `BUILD` list: the platform's `scripts/`, its workflow, `engine/`, `crates/engine`,
`crates/app-host`, its `gpui_` backend, any `crates/**/*linux*` or `*windows*` file, `Cargo.lock`,
`rust-toolchain.toml`, `version.env` and the helpers those builds run). The installers and the multi-distro install
tests also need a `FULL` path: the platform's `scripts/`, its workflow or `engine/`. `Linux GPUI (arm64)` and `Windows GPUI (arm64)` build on
`main`, releases, and pull requests labelled `full-ci` (and `Linux GPUI (arm64)` when `engine/prebuilt/linux-arm64.tsv` changes), and skip regular pull
requests. A run without
installers smoke tests the x64 app inside `Windows GPUI (x64 build)`, so `Windows GPUI (x64)` shows as skipped there. Any other pull request (or draft pull request without `full-ci` or `land`) shows
`Linux GPUI (x64)`, `Windows GPUI (x64)` and `Windows GPUI (arm64)` as skipped, while `GPUI lint`, `GPUI Linux` and `GPUI lint (Windows)`
build and test what it changed. A job is skipped only when `identity` clearly answers `false`, and never in a release: without a
clear answer it runs and fails.

The CI gate calls `scripts/ci/plan.mjs` to select desktop jobs. Check the gate outputs and the reusable platform workflows before changing the runner matrix.

`installer-check.ps1` waits out the installer's own 30-second limit three times, so its checks have seven shards: `1` is
the installed copy's update and uBlock Origin settings, `2`, `3` and `4` are the updates something blocks, `5` is the locked legacy file,
`6` is the blocked installers and `7` is an update while a scanner reads `Ardia.exe`. Every shard but `6` alone checks the
install, its registration and the uninstall. A shard whose last update was blocked installs once more after it.
Unversioned Arm64 runs pass the installer `/waitlimit=3000`, so its three waits take 3 seconds. x64 runs and
every release leave the 30 seconds that ship, and each blocked update fails if setup gives up before its limit (#17246).

An unversioned full run gives each shard its own free runner: `Windows GPUI (x64)` and `(arm64)` run `6` and `1`, and
the five `Windows GPUI update` jobs per CPU package the same binaries again and run `2` to `5` and `7`. `6` needs no app, so it
runs while the build compiles. These jobs and `Windows GPUI smoke (x64)` start with the build, not after it: they check
out, restore the engine and set up their tools, then wait for `windows-<cpu>-bins`. The wait asks the artifact service
the upload and download actions use, not the REST API, so it costs nothing from the
[API budget](ci-api-budget.md). A build that fails uploads `windows-<cpu>-build-failed-<attempt>`, which ends a wait
that has no binaries yet. A build that fails after its upload turns the run red, but tests that already took its
binaries go on. Binaries older than the run's `identity` job, or than the build's last failure, don't count: re-running
every job, or a failed build, waits for the new binaries, and re-running only a test job reuses those of a build that
passed. The build uploads its binaries before it saves its Cargo cache (#17175).

For releases, `_os-windows.yml` builds each installer once per CPU. Four jobs verify its SHA-256 before running shards `1,6,7`, `2`, `5` and `3,4`. Publication waits for every group. See `scripts/ci/workflow-paths.test.mjs`.

`GPUI macOS (native)` runs on 12 vCPU at $0.160/min so every ready pull request stays under 4 minutes (on 6 vCPU it took 246 s median / 295 s max, whereas warm 12-vCPU runs take ~114–140 s plus queue, keeping billed cost roughly neutral per run). The bundle stays on 6 vCPU: in #8593, packaging on 6 vCPU cut median billed units from 108 to 60 and added 0.3 minutes across eight runs per tier.

macOS 27 ships Xcode 27; the Mac and iPhone workflows pin Xcode 27.1 with `DEVELOPER_DIR`. The engine trees live on
Blacksmith sticky disks (`spec/engine/ci.md`). The release jobs move in their own PRs so a release never rides on a
runner change (#8419 moved `checks` and the Linux and Windows feed signing, and dropped `sign` and `intel-sign` to 6 vCPU). Issue #8413 tracks moving the rest.

## The check

`scripts/ci/runners.test.mjs` checks the Blacksmith labels in every workflow against `.github/actionlint.yaml`.
`BLACKSMITH_ALLOWED` pins the runner expressions for `root-tests`, the CLI, the macOS script tests and the Linux and Windows CI
tests, including the GitHub release and Windows Arm64 branches. Update both lists and the testing guide when changing these routes.
Keep vouch gates on `ubuntu-24.04` and record why a paid runner is needed in the commit.

The privileged workflows (`land.yml`, `land-tables.yml`, `vouch-*.yml`, `cla.yml`, `stale.yml`, `engine-command.yml`, `engine-store.yml`)
run only on `ubuntu-24.04`: `.github/land/gate.test.cjs` (`REVIEWED_RUNNERS`) flags any other runner as a changed
execution environment.

## Caches that make it fast

- Turborepo's remote cache is on for the org (Blacksmith Settings › Caching) and reaches only Blacksmith jobs; on
  GitHub's runners `pnpm typecheck` and the turbo test tasks run in full.
- `mobile-core.yml` `rust` and `android` keep Cargo, rustup and `target` on two Blacksmith sticky disks,
  `mobile-core-lint-linux-v1` and `mobile-core-android-linux-v1` (#18497). Only a successful push to `main` commits them;
  every other run mounts them with `commit: "false"` under a throwaway overlay. Above 20 GiB, `prune-sticky` first drops the
  Cargo and Gradle downloads read longest ago, until they take a quarter of that, and only then build outputs.
- The Android job in `mobile-core.yml` runs Gradle with `--build-cache`, and `~/.gradle` links to its sticky disk. The
  Gradle cache in `actions/cache` stays, because `android-engine` and `android-release.yml` restore it: pushes to `main` save it
  when no copy for the build file hash is left. That save trims a hard-linked copy, so the disk keeps the transforms.
  The disk's own Gradle home is trimmed only above 6 GiB. Gradle and Kotlin daemons must end before the disk is unmounted.
- `_mobile.yml` `ios` restores the prebuilt simulator XCFramework and the Swift package checkouts from `actions/cache`, and only a
  push to `main` saves them (#20184). When the XCFramework's key matches, the job skips the Cargo cache and the Rust build.
- Give Xcode's `COMPILATION_CACHE_LIMIT_SIZE` a unit, such as `3G`. A bare number is bytes, so `512` kept clearing the
  cache while the app and the simulator tests in `mobile-core.yml` were reading it (#17241).
- A job that runs beside a build saves its own Cargo cache on `main` and falls back to another job's when it has none.
  `rust-lint` uses `workspace-Linux-X64-lint` (#20092), Windows `check` uses `workspace-Windows-X64-x64-check` (#20091) and macOS
  `clippy` uses `workspace-macOS-ARM64-clippy` (#20183); each falls back to its build's. Windows `clippy` uses
  `workspace-Windows-X64-x64-clippy` and falls back to `check`'s (#20147). For all but `rust-lint`, `main` saves each cache
  key at most once per UTC clock hour. A new lockfile or toolchain makes a new key, so it can add a save in the same hour.
  Cargo 1.100 keeps compiler output in `target/<profile>/build/<package>/<hash>/out`, with no `deps` or `.fingerprint` folder,
  and build scripts and fingerprints there have no file extension either. Trim a cache with `test-runner.py`, never with a
  `find` or glob in a workflow: the macOS and Windows `clippy` jobs drop test programs with `prune-test-programs`.
  Before a save on `main`, a Windows CI `build` drops the debug artifacts and `check` drops the release ones, so neither
  cache carries the other job's files.
- The GPUI jobs keep their Cargo registry and `target` through `.github/actions/rust-env` and `rust-cache-save`, keyed
  `<prefix>-rust-<toolchain>-{main-<lockfiles hash>-<UTC window or source tree> | pr-<N>-<lockfiles hash>}`.
  Pull requests first restore the newest matching `main-<lock>-*` cache. The unsaved `-latest` key forces a prefix
  match because an exact PR key would otherwise win even after main publishes fresher artifacts. Only a miss tries
  the PR's own immutable key, then main's newest same-toolchain cache, the legacy main key and any fallback job's
  main keys. Pushes, dispatches and reusable workflow runs keep one restore with a main key and only main prefixes.
  A matching main cache sets `main_lock_hit=true` even on a prefix hit. Neither that hit nor an exact PR hit saves
  a PR cache. Only same-repository PRs on Blacksmith can save their own key after both miss. Forks are read-only.
  Blacksmith saves each new main source tree by default, and its Linux, Windows, and macOS runners keep those
  caches in Blacksmith's own cache rather than GitHub's repository cache. GitHub-hosted runners use GitHub's
  repository cache (30 GB since December 2026), where pull requests only restore and `main` saves one cache per
  lockfile per UTC day by default. Setting `cache_window_hours` switches `main` to a fixed UTC window on both
  GitHub-hosted and non-Clippy Blacksmith runners (the window must divide 24; daily keys end in `YYYYMMDD` and
  shorter windows append their zero-padded starting hour, such as `-08` for 08:00 through 09:59 UTC). In `gpui.yml`,
  `macos-lint` (`gpui-macos-clippy-v3` on Blacksmith, `components: clippy`) and `macos` (`gpui-macos-v4` on
  Blacksmith) both rotate on the Rust source tree. A two-hour window left Clippy rechecking `state` and
  everything above it on most pull requests, which kept the job over 60 seconds. `macos-lint` sets
  `CARGO_INCREMENTAL=1`: Cargo ignored `profile.dev.package.<crate>.incremental` on the runner, so its caches held no
  incremental state and an `app` edit took 33 seconds of Clippy instead of 13. `prune-lint` now fails when that
  state is missing. In `lint`, rustfmt and the pattern lints run under `nice` so that Clippy gets the 4 vCPUs first (#16433). The Windows GPUI
  tests compile and run in `GPUI Windows (x64)` on `blacksmith-16vcpu-windows-2025`, which alone restores and saves that cache. The `Caches` workflow keeps only `main`'s newest copy of each, one prefix per architecture
  (`--main-only` and `--newest-only` in `caches.yml`, checked by `scripts/ci/prune-caches.test.mjs`), and deletes the
  GPUI Linux prefixes outright (`--drop-prefix`), since only Blacksmith saves those now.
  Paid Windows GPUI test and packaging builds set `cache_toolchain: "false"` so retried rustup runs alongside the
  Cargo restore. Launch the worker directly with Git Bash and `nohup`, redirecting all three standard streams so
  the launch step can return immediately. The worker writes its own log and atomically publishes the status that
  the join step checks. Keep the ARM64 target on the cross-build. The job log's `Cargo cache:` line explains the save decision.
- A mixed change can narrow macOS Clippy to native inputs. Keep the full affected set for native test
  discovery. Linux covers portable tests, but a portable dependency can also reach macOS-only tests
  in UI, WebKit, sync and import readers. Verification only sees the inventories the jobs actually list.
- Blacksmith's Windows runners have a signed-in desktop (session 1, Explorer, a 1024x768 screen) and no Defender, so
  `attached_windows`, `refusal_dialog_attached` and the `gpui_windows` checks run there (#16307). Shards on `windows-latest`
  spent 30 seconds each on setup, and one NTFS test that takes under 5 seconds on Blacksmith took 41 to 50 there.
- `GPUI Windows (x64)` runs the desktop harnesses one at a time, and up to two headless sweeps, while Cargo is still compiling
  (#18217). Tests that may open a window wait until the last harness ends.
- When a test program in `GPUI Windows (x64)` dies with a native code such as `0xC0000409`, `test-runner.py` prints
  `CRASHED with`, the reason and the functions each thread was in (#19048). Programs started from Git Bash inherit an error
  mode without crash dumps, so the runner turns them back on; its `DLL not found` dialogs stay off, because they would wait
  for a click. `/DEBUG:SYMTAB` gives the names; without `/DEBUG:NONE` before it, `lld-link` also writes a PDB (179 MB
  for the app). Never upload a dump: it holds the process's whole environment, and anyone can download this repo's artifacts.
- `windows-build` and `windows.yml`'s x64 build compile incrementally, except in a release. On 8 vCPUs an `state` edit
  rebuilds the tests in 30 seconds instead of 102 and the app in 19 instead of 68. Saves keep the state of the slowest
  crates in `target/windows-incremental`, because `rust-cache-save` deletes every `incremental` folder.
  Package builds compile one unit per crate, so `WINDOWS_INCREMENTAL_UNITS` keeps one; a second is stale (#18024).
  `WINDOWS_TEST_INCREMENTAL_UNITS` keeps two, library and test, plus one for `integration-`.
  A fresh Windows VM writes slowly for its first 10 to 45 seconds, so every extra gigabyte in those caches costs restore time.
  In the test cache, keep the state of the test builds as well as the libraries. It is most of the 3 GB test cache, but without it an
  `state` edit took 105 to 116 seconds to build on 8 vCPUs instead of 39 to 41, and restoring the older 1 GB cache was only
  about 15 seconds faster (#16548).
  It also keeps `gpui`'s library and test state, about 0.6 GB compressed. On 8 vCPUs a
  one-line `gpui` edit rebuilt the tests in 38 and 95 seconds with it, and in 124 and 131 without (#17417).
- `macos` compiles its tests incrementally too. On 6 vCPUs, three real pull request diffs rebuilt in 60, 62 and 33 seconds
  instead of 100, 106 and 120 (#17133). `stage-macos-incremental` keeps the state of the slowest crates
  (`MACOS_INCREMENTAL_UNITS`) in `target/macos-incremental` and fails when the build left none.
  A cold build of only other crates, such as `doctor`, stages nothing and saves no cache. It adds 2.2 GB to the compressed
  cache, about 11 seconds to download and unpack. Cargo names incremental units differently, so a cache built without it matches no
  workspace crate: change the cache prefix with the setting. The bundle builds without it, and `prune-bundle` drops the state.
- Pull requests restore the Windows test cache that `main` saved, so a push to `main` that changes shared or Windows code
  runs every Windows test when `main` last saved that cache 30 minutes ago or more (`windows-cache` in
  `gpui.yml`, `--refresh-windows` in `plan.py`). The age comes from the `gpui-windows-cache-saved` artifact, uploaded after the save. Before that, most pushes skipped Windows. Pull request builds took
  a median of 144 seconds after 30 minutes or more without a Windows run on `main`, and 95 before that (#16548).
- Pull requests also restore the x64 app cache (`gpui-win-app-v4-x64-ci-package-pax-inc`) that `main` saved, and most pushes skip
  that build. On 2026-12-25 Blacksmith twice dropped it within 68 minutes of a save, and pull requests then compiled from nothing
  (#16874). The PR shepherd starts `windows.yml` on `main` with `build=x64-app` when neither the last `windows-app-cache-saved`
  artifact, its own last start nor the last manual run of `windows.yml` on `main` is under 45 minutes old. A cron can't do this: GitHub ran `caches.yml`'s 15-minute schedule
  every 4 to 8 hours. Main pushes alone left the cache over an hour old 31% of the time.
- The 45 minutes don't cover every drop. On 2026-12-26 Blacksmith twice dropped every Windows x64 cache, the engine's included,
  within 29 and 35 minutes of `main`'s last save, and builds took 179 to 216 seconds instead of 10 to 75 (#17575). It drops the Arm64 app
  cache too. So `main`'s x64 and Arm64 builds upload the archive they just packed as the unzipped artifact
  `windows-<cpu>-cargo-<toolchain>.tar.zst`, kept 3 days, after their binaries and cache.
  A `release.yml` run on `main` does the same with its release build as `windows-<cpu>-release-cargo-<toolchain>.tar.zst`, kept 7 days
  because releases are rarer, and only a versioned build restores it (#18034).
  `rust-env`'s `fallback_artifact` restores the newest one from `main` in 16 parallel parts, only when no cache matched, while Rust installs (#17246).
  Join the parts into a file before unpacking: piping them through Git Bash's `cat` into Windows `tar` took 135 seconds, a file 17.
- `GPUI Windows (x64)` does the same for its test cache, which Blacksmith dropped 22 minutes after a save (#17583). `main` uploads
  `gpui-windows-cargo-cache-x64-<toolchain>.tar.zst`, kept 2 days, after the `gpui-windows-cache-saved` marker. At 3.7 to 3.9 GB it adds
  about 30 seconds to a `main` run that uploads it. A 3.5 GB copy restored in 49 to 60 seconds on a fresh runner, and a cold build took 268. 40 parts were no faster than 16.
  `fallback_workflow` names the one workflow whose `main` runs may supply a copy, so `gpui.yml` and `windows.yml` never restore
  each other's. The cache carries its lockfile hash in `target/gpui-lock-hash`: a copy has no cache key to show it, and a focused build
  must turn on `UNIFY_CRATES` when it matches, or Cargo rebuilds dependencies with other features.
- A push to `main` that saves one of these three caches uploads its copy only when it has to (`windows-cache.sh copy-is-fresh`, #17643).
  It keeps the newest copy when the same workflow made it on `main` under 6 hours ago from the same `Cargo.lock`. A manual run, a run that
  matched no cache, and any lookup that fails or takes too long still upload, so a copy can be about 6 hours behind `main`, plus the time to the next save.
- `release.yml`'s `build` and `intel-build` do the same for the Mac app (`scripts/release/macos-cargo-copy.sh`, #18869): Blacksmith dropped their
  caches between releases, so every release compiled from nothing. A run on `main` uploads `macos-<cpu>-release-cargo-<toolchain>-<xcode>.tar.zst`,
  kept 7 days, and a build that matched no cache restores the newest one `release.yml` made on `main`. A restored copy counts as a match, so the build
  skips `cargo fetch` and keeps its Metal shaders. Releases are dispatched by hand, so here a manual run also keeps a copy under 6 hours old with the
  same `Cargo.lock`, as long as a cache matched. An exact cache hit still replaces a missing or old copy. A run whose `gpui_ref` is another commit
  never uploads one, so a copy's `Cargo.lock` is always its run's. The upload adds to the job signing waits for. These artifacts are zipped, unlike the Windows ones.
- Every Windows Cargo cache save logs one `Cargo cache pack stats:` line (`windows-cache-stats.py`, #17970): the packed size, `target/` by kind of file,
  and hashed outputs that are orphaned (no fingerprint has their hash) or duplicate (all but the largest copy of a name). `deps/*` also counts
  `build/<crate>/<hash>/out/`, where Cargo puts compiler outputs on Windows. The two counts can overlap, a hard-linked file counts once per name,
  and a duplicate can still be in use with other features, so neither is a safe-to-delete list. `incremental=` is `target/windows-incremental/`
  with its rustc session count and four largest crates, and `other_top=` names the three largest parts of `other` when it is over 50 MB (#18003).
- `stage_incremental` keeps one completed rustc session per `<crate>-<hash>/` and drops crashed `s-*-working` ones with their locks (#18003).
  rustc names a session `s-<time>-<random>-<hash>` but its lock `s-<time>-<random>.lock`. Pruning restores the folder's modification time,
  because the next run moves the state back and picks what to keep by that time.
- On a warm macOS or Windows test build, select `test-features` alongside the requested packages.
  Focused Windows pushes also need it on a lockfile miss so the next full PR can reuse the saved dependency
  features. Keep fresh tests for packages used only for feature unification when pruning a scoped cache.
  Its manifest contributes dev-dependency features without a library or binary target. Its empty `unify` example needs
  the `harnesses` feature on purpose: without that, every local `ui` check would build `app` too (#16558). Focused
  Windows app builds enable `focused-windows` to compile the existing `attached_windows` source through
  this package when `gpui_platform` is outside the scope. Cargo applies `--lib` to every selected package.
  Keep the harness dependencies aligned with `gpui_platform` when dependencies change.
  Check a full build followed by a focused one in the same target directory using Cargo JSON artifacts.
  No third-party library should rebuild, and only requested packages should produce library tests.
- Native macOS, macOS lint, bundle and both release jobs defer Metal installation (`metal: "if-needed"`) when the
  active profile contains a nonempty shader library and stamp and Xcode is known. The GPUI build script still checks
  the generated header and shader source. The first compiler or linker invocation installs under a job-local file lock.
  Missing outputs or an unavailable fallback require eager setup.
- On warm focused macOS builds, `attached_macos` runs while Cargo compiles the rest of the batch. Join it before
  running libtest chunks, WebKit, headless or foreground tests so Core Animation can service its run loop on time.
  Keep tests that can take focus or show foreground windows in the serial group.
  On macOS and Windows test cache saves, compare Cargo fingerprint stems with workspace metadata to retire
  deleted test and binary targets. Keep every selected unit and its transitive inputs. Before retaining
  untouched targets, propagate deleted and superseded inputs to inactive consumers. A different profile,
  feature set or source path can still be needed by another target. Cargo can also rebuild a library in
  place without changing its fingerprint. An inactive test older than a directly linked workspace rlib
  will relink anyway. Keep fresh integration tests warm and check Cargo JSON for extra rebuilds. A full
  macOS build can drop unselected tests in the packages it built. Cargo reports promoted binaries under
  `debug/` but needs the matching unhashed executable in `build/<crate>/<hash>/out/` to avoid relinking.
  On macOS, remove inactive promoted binaries only when the corresponding bin output matches byte for byte.
  Remove unhashed test copies only when the hashed original matches. Build scripts can generate files named
  like compiler scratch. Check the per-category MiB logs and the largest inactive binary names before
  treating inactive bytes as savings.
- `scripts/dev/agent/run` on CI restores the Cargo cache the GPUI workflow saved on `main`: `macos` and `ubuntu` runs are on
  Blacksmith, where that cache lives. `--ci` without `--runner` picks Ubuntu unless the command, or a script it runs,
  needs a Mac (#13427), and prints which and why. `scripts/ci/agent-check-node.sh` skips Node and ast-grep only for a plain
  `cargo` command that can't start them; anything it can't read gets both. The Mac run sets the same `RUSTFLAGS` and `CARGO_INCREMENTAL` as `GPUI macOS (native)`, or nothing in it
  would match. The Ubuntu one links with lld where the GPUI job uses mold, so it still rebuilds. `macos-26` and
  `macos-15` runs build from scratch. Windows runs skip Cargo cache restore because `gpui-windows-v5` lives on Blacksmith in `-tar-v1` / `-tar-zstd-v2` format.
- An x64 Linux agent run whose command, or a script it names, reaches the Android build gets the finished Rust core (Arm64, x86_64 and the JVM tests' library) that
  `mobile-core.yml` built on `main` from the same sources (`.github/actions/android-core` has its key; `android-release.yml` repeats the list, and a test keeps both equal). The
  cache can lose it within half an hour, so `main` also uploads a copy for 14 days. Before the command starts,
  `build-android-core.sh --check` compares it with the sources and a core that doesn't match is removed. That check is stricter than the key on purpose:
  any change to the root `Cargo.toml` or `Cargo.lock` builds the core again. Such a run sets `ARDIA_MOBILE_PROFILE=mobile-ci`,
  also when no core was found, so the cache never changes what a command builds; pass `--profile mobile` for the release profile. Keep calling
  `scripts/mobile/build-android-core.sh --abi arm64-v8a --host` in the command: it takes 5 seconds with that core and about
  two minutes without. `film-android` uses its x86_64 part. Pull requests build only Arm64
  and save nothing, so they don't pay for it (#17592, #17626). Build all parts in one call: a second call for another ABI
  marks the first one's parts as outdated.

## Cost

GitHub's standard runners are free for this public repository. Blacksmith bills the allowlisted jobs by the minute at
half GitHub's paid rate; larger machines use minutes in proportion to their vCPUs, and one 6-vCPU macOS minute counts
as 20. Usage is on the Blacksmith dashboard (app.blacksmith.sh).
