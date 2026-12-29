# CI runners

Short jobs run on GitHub, heavy jobs run on Blacksmith. GitHub's runners are free for this public repository, but every
pull request, bot, release and agent run in the org shares one cap on jobs at once, and only five of them can be Macs.
Blacksmith has no cap. So a job that compiles, runs a test suite or takes much over a minute goes on Blacksmith, even
when GitHub's machine would be free and just as fast. Speed comes before cost.

On 2026-12-22 heavy jobs filled GitHub's cap: seven-second gates waited three minutes at the median and 22 at worst,
and `GPUI lint (macOS)` waited up to 30 minutes for a five-minute run. Compare queue time plus run time, never run
time alone, before moving a job to GitHub.

Still on GitHub on purpose: every vouch gate and the manual merge check (untrusted code starts no paid job, and the landing
rules pin their machine), `checks.yml`'s repository tests (`signed-carryover.test.mjs` starts a script that changes
keychains and refuses any machine but GitHub's, and `crash-report-test.test.mjs` needs a network namespace with only
loopback, which Blacksmith doesn't give), signing and notarizing, Windows verification, and the release and packaging jobs in
`release.yml`, `linux.yml` and `windows.yml`.

GitHub's five Macs are left to these jobs, which `GITHUB_MAC_JOBS` in `scripts/ci/runners.test.mjs` lists:
- `agent-check.yml` runs that ask for `--runner macos-26` or `--runner macos-15`. Only these need that macOS version, so
  they wait for a free Mac.
- `release.yml` `sign-package`, `intel-sign-package`, `appcast-deltas`, `intel-appcast-deltas`, `gpui-smoke`, `gpui-smoke-rn` and
  `gpui-update-smoke`, which hold signing keys or the team's certificate. `gpui-invariants` reads the app's windows through
  Accessibility, which macOS withholds on Blacksmith's Macs because their screen is locked (#16308). `macos-tests (signed)`
  runs `signed-carryover.test.mjs`, which changes keychains and skips itself anywhere but on GitHub's machines.
- `ios-release.yml` `upload` and `engine-pgo.yml` `train` for Mac engines.
- `macos-scripts.yml` `test`, a few minutes on a pull request that changes a Mac-only script test or a script it names
  (#10104). A free Linux job decides first, so other pull requests take no Mac.
- `mac-keyboard.yml` `test`, about ten minutes on a pull request that changes keyboard or activation code in Ardia's Mac windows (#18152).
  Its tests ask macOS which window has the keyboard. On Blacksmith's macOS 27 Macs a test app can't come to the front, so
  no window has it there. A free Linux job looks at the changed lines first, so other changes to those files take no Mac.

## When a release needs the machines

GitHub starts waiting jobs oldest first and has no priorities. `scripts/agent/ci-lane release --minutes 90 --reason "nightly 2"`
holds CI for a release, and `scripts/agent/ci-lane normal` gives it back. A hold always ends by itself, after four hours at
most. `scripts/release/nightly.mjs` does both for the builds it starts. `scripts/agent/run` waits for it before a CI run; the release's own runs set `ARDIA_CI_LANE=release`. Pull request
workflows don't obey it yet (#13659).
Start any other workflow by hand with `scripts/agent/start-workflow <workflow>.yml --ref <branch>`, which waits for the
hold and then runs `gh workflow run` with the same arguments (#18780). Plain `gh workflow run` skips the hold, so only a
release's own workflows (`release.yml`, `arch.yml`, `deploy.yml`, `ios-release.yml`) are started with it. Before you
re-run a workflow by hand, look at `scripts/agent/ci-lane show`. The switch is a file on the `ci-lane` branch, read through git, so it costs no API quota.

## GitHub runners (short jobs)

| Label | Machine | Used for |
| - | - | - |
| `ubuntu-24.04-arm` | Native arm64 | `scripts/agent/run --runner ubuntu-24.04-arm`; otherwise reserved for lightweight native ARM64 checks |
| `ubuntu-24.04` | 4 vCPU, 16 GB | the Land gate, vouch, CLA, stale, the PR shepherd, caches, every `gate`, `changes`, `plan`, `identity`, `coverage`, `tables` and verdict job, `checks.yml`, conventions, the site and telemetry deploys, symbolication, the engine bots, `gpui.yml`'s `GPUI Linux shards` check and Linux `engine-smoke`, the `linux.yml` and `windows.yml` GPUI jobs of a pull request that skips the package build, the Windows source pack, the release's `preflight`, `checks`, `checks-macos`, `linux-sign`, `linux-rpm-sign`, `windows-sign`, `publish` and `aur`, the iPhone release's App Store Connect jobs |
| `macos-26` | M1, 3 vCPU, 7 GB | `release.yml` `sign-package` and `intel-sign-package` (signing, notarization, packaging and symbols), `appcast-deltas` and `intel-appcast-deltas` (Sparkle deltas and feed generation), `gpui-invariants`, `gpui-smoke`, `gpui-smoke-rn` and `gpui-update-smoke`, `ios-release.yml` `upload` (App Store Connect TestFlight `.ipa` upload via `xcrun altool`), `macos-tests (signed)`, `macos-scripts.yml` `test`, `scripts/agent/run --runner macos-26` on CI |
| `macos-15` | M1, 3 vCPU, 7 GB | only `scripts/agent/run --runner macos-15`, by hand, to try something on the oldest macOS GitHub still has (Ardia supports 14 and later); no Cargo cache |
| `windows-latest` | 4 vCPU, 16 GB | `windows.yml` `gpui-x64`, `gpui-x64-smoke`, `gpui-x64-update` and `gpui-x64-installer` (packaging, smoke and installer checks of full runs and releases), `gpui.yml` Windows `engine-smoke`, `core-rs (windows-latest)`, `scripts/agent/run --runner windows-latest` (commands that need the desktop, such as `film-flow`) |
| `windows-11-arm` | 4 vCPU, 16 GB | the native Windows Arm64 installer verification (`windows.yml` `gpui-arm64`, `gpui-arm64-update` and `gpui-arm64-installer`, packaging the binaries `gpui-arm64-build` cross-compiled), `scripts/agent/run --runner windows-arm` |

Linux jobs pin `ubuntu-24.04`, the release Blacksmith's `ubuntu-2404` image mirrors. `ubuntu-latest` is Ubuntu
26.04 now, whose system binaries link libraries the Linux packaging tests don't map (`libselinux.so.1`,
`libsystemd.so.0`). `ubuntu-latest` and `macos-15` stay allowed for a job that has been checked on them.

In `gpui.yml`, the scope job plans crates with `gpui-plan.py`, which parses the workspace `Cargo.toml` manifests
directly via Python's `tomllib` so `plan` does not install the pinned Rust toolchain. On pushes and pull requests
that change `crates/`, `scripts/ci/gpui-*` or `gpui.yml`, `GPUI planner tests` runs `gpui-tests.test.py` on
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
runners with fewer than 6 cores `gpui-tests.py` builds the test binaries before Clippy instead of beside it, and
`GPUI_TESTS_COMMAND_TIMEOUT` overrides its 40-minute limit per command.

## Blacksmith allowlist (paid)

| Label | Jobs |
| - | - |
| `blacksmith-32vcpu-ubuntu-2404` | `engine-android.yml` `chromium` (full Android Chromium build), `engine-ci.yml` `pr-tree` and `main-tree`, `engine-pgo.yml` `build` (Linux and Windows x64 cross-builds need the Chromium sticky disk), `engine-seed-tree.yml` `chunk`, `engine-series-base.yml` `pack-linux` |
| `blacksmith-16vcpu-ubuntu-2404` | `mobile-core.yml` `android` (with an empty Cargo cache it ended after 450 s on 4 vCPUs, 301 s on 8 and 216 s on 16, #16357; its sticky disk holds Cargo and Gradle, #18497), `gpui.yml` `linux` (build-only with sticky disk + `CARGO_INCREMENTAL=1`, fanning shards to `blacksmith-4vcpu-ubuntu-2404`; costs the same as 8 vCPU only while it stays under 60 s), `linux.yml` `gpui-x64` (x64) for releases only (`inputs.version != ''`), `android-release.yml` `release` |
| `blacksmith-16vcpu-ubuntu-2404-arm` | `linux.yml` `gpui-arm64` whenever it builds the packages (on arm64/engine/packaging `main` pushes, releases, `full-ci`, and `prebuilt-engines-linux-arm64.tsv` changes) |
| `blacksmith-8vcpu-ubuntu-2404` | `scripts/agent/run --ci` (the default runner) and `--runner ubuntu`, `linux.yml` `gpui-x64` (all unversioned x64 `ci-package` builds with sticky disk, including full CI), `deploy.yml` `docs` and `dashboard`, `deploy-site.yml` `build` |
| `blacksmith-8vcpu-ubuntu-2404-arm` | `linux.yml` `gpui-verify-arm64` (X11 and Wayland smokes, one runner each) |
| `blacksmith-4vcpu-ubuntu-2404` | `linux.yml` `gpui-verify` (X11 and Wayland smokes, one runner each) and `gpui-install` (one runner per deb, RPM and Flatpak suite), which start with the build and wait for it, `gpui.yml` `linux-test` shards, `linux-engine-fixtures.yml` `checks`, `kani.yml` `prove`, `rust.yml`'s Linux test jobs, `mobile-core.yml` `rust` and `android-engine`, `gpui.yml` `lint` and `windows-lint` (sticky disks + `CARGO_INCREMENTAL=1`, finishing well ahead of the GPUI critical path at half the 8-vCPU rate) |
| `blacksmith-2vcpu-ubuntu-2404` | `engine-ci.yml` `keepalive` (Mon/Thu sticky-disk mount without repo checkout) |
| `blacksmith-8vcpu-windows-2025` | `scripts/agent/run --runner windows` (the same commands took 17 to 50 minutes on four-core `windows-latest`) |
| `blacksmith-16vcpu-windows-2025` | `gpui.yml` `windows-build` (compiles the Windows GPUI tests and runs them in place, GUI harnesses included), `windows.yml` `gpui-x64-build` (a run without installers also assembles and smoke tests the app here; full runs and releases do that on free `windows-latest`), and `windows.yml` `gpui-arm64-build` (cross-compiles `aarch64-pc-windows-msvc` before `gpui-arm64` runs native verification on `windows-11-arm`) |
| `blacksmith-12vcpu-macos-27` | `gpui.yml` `macos` (runs on every ready pull request that touches macOS-native/shared UI/GPUI/workspace code so it stays well under 4 minutes), `engine-ci.yml` `pr-mac` and `main-mac` (incremental engine builds, kept off the contended 6-vCPU Mac pool, #16256; `main-mac` overlaps `publish.sh` with `mac_tree.sh pack`), `mobile-core.yml` `xcframework` (Simulator-only `mobile-ci` + Debug Xcode CAS), `engine-pgo.yml` `build` (macOS and Windows arm64 need the Apple Silicon engine builder for the instrumented Chromium compile), `engine-seed-mac.yml` `chunk`, `engine-series-base.yml` `pack-mac`, `release.yml` `build` and `intel-build` (compile and hand off unsigned archives with dSYMs) |
| `blacksmith-6vcpu-macos-27` | `scripts/agent/run --runner macos`, and `--ci` runs whose command needs a Mac, `gpui.yml` `macos-lint`, `rust.yml` `core-macos`, `perf-gate.yml` `test`, `ios-release.yml` `release` (archives, signs and exports the `.ipa` on Xcode 27.1; TestFlight upload runs on free `macos-26` and App Store Connect polling runs on free `ubuntu-24.04`), `mobile-core.yml` `ardia-ui` (`swift test` on its own machine, because behind the simulator tests and app build it pushed iPhone pull requests past 5 minutes; it still ends before `xcframework`, #16333), `gpui.yml` `bundle` (PR/tag DMG only; skipped on `main` pushes), `release.yml` `macos-tests` (sync and four root suites when preflight needs fresh coverage; no secrets), `release.yml` `intel-launch` (Rosetta 2 launch check: on free `macos-26` the `x86_64` app hung past 180 s with an empty `app.out.log` and an orphaned `Ardia` process, #10622) |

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
on 8 threads (`scripts/linux/rustc-threads.sh`): `ardia-ui` and `ardia-app` compile one after the other and each spent about 55
seconds there on one thread, so more vCPUs alone didn't help. The wrapper sets `RUSTC_BOOTSTRAP` itself, because exporting it
recompiles every dependency. Releases and x64 keep the stable single-threaded frontend. `full-ci` builds
without it took 183 to 199 seconds against 95 for the fast build (#17449).

`deploy.yml` builds the docs and dashboard on the runner, in the same pinned Alpine image production uses, and sends
Hexclave a Dockerfile and one `app.tar` (#16292). Hexclave's own builder has one worker and a slow disk: there the docs' npm installs
and Next.js build took 190–420 seconds and copying the dashboard's 48,000 `node_modules` files took 35. Keep `RUN` out
of each Dockerfile's last stage, and the deploy key out of the build step (`scripts/ci/infra-deploy.test.mjs`).

`linux.yml` and `windows.yml` build the x64 app, package it and smoke test it on `main`, on a release, on a pull
request labelled `full-ci`, and on a ready-for-review pull request whose diff touches a packaging, platform, engine or dependency path
(each `identity` job's `BUILD` list: the platform's `scripts/`, its workflow, `engine/`, `crates/ardia-engine`,
`crates/ardia-app-host`, its `gpui_` backend, any `crates/**/*linux*` or `*windows*` file, `Cargo.lock`,
`rust-toolchain.toml`, `version.env` and the helpers those builds run). The installers and the multi-distro install
tests also need a `FULL` path: the platform's `scripts/`, its workflow or `engine/`. `Linux GPUI (arm64)` and `Windows GPUI (arm64)` build on
`main`, releases, and pull requests labelled `full-ci` (and `Linux GPUI (arm64)` when `packages/ardiacore/prebuilt-engines-linux-arm64.tsv` changes), and skip regular pull
requests. A run without
installers smoke tests the x64 app inside `Windows GPUI (x64 build)`, so `Windows GPUI (x64)` shows as skipped there. Any other pull request (or draft pull request without `full-ci` or `land`) shows
`Linux GPUI (x64)`, `Windows GPUI (x64)` and `Windows GPUI (arm64)` as skipped, while `GPUI lint`, `GPUI Linux` and `GPUI lint (Windows)`
build and test what it changed. A job is skipped only when `identity` clearly answers `false`, and never in a release: without a
clear answer it runs and fails.

Adding `full-ci` to an open pull request that changes a file in `linux.yml`'s `paths` starts it again (#17704).
For any other pull request, start it by hand twice, because one run covers one CPU:
`scripts/agent/start-workflow linux.yml --ref <branch> -f cpu=x64 -f build=everything`, then the same with `cpu=arm64`. No other label starts it: `land` changes nothing it builds on a ready pull request,
and marking such a draft ready starts it anyway.

Adding `land` or `full-ci` starts `windows.yml` again, and `scripts/ci/windows-reuse.mjs` skips each job whose newest run on
the same head passed with the same scope. Every pull request run records that scope as a hash per job in a `Windows job scopes`
notice on `identity`. The build number isn't part of it, since it changes with every commit on main. A build runs again whenever
a job that waits for its binaries does, and a job counts as passed only if its build passed in the same run. Runs over 24 hours
old, from before a base change or without a readable notice don't count, and a failed lookup or "Re-run all jobs" runs
everything. A job that reads a new `needs.identity.outputs` value needs it in `JOBS` in that script
(`windows-reuse.test.mjs` checks). `vouch.cjs` tells a fork's fully reused run from one its gate held back by `identity`,
which succeeds only in the first, so keep that job running.

`scripts/ci/linux-reuse.mjs` does the same for `full-ci` on `linux.yml`, with a `Linux job scopes` notice and a check per
install suite (#17755). After a green run that already packaged everything, `full-ci` adds arm64 and the four other
distros. Those installs wait for `linux-ci-bins-x64`, so `Linux GPUI (x64)` builds again, while the scripts, the verify jobs
and the suites that passed don't run again. After a run without installers only the scripts are kept: its x64 build uses the
runner's own glibc, so it can't stand in for one that other distros install. `linux-reuse.test.mjs` checks each job's scope.

A manual `windows.yml` run without a version on a branch other than main cancels the one before it on that branch. Start one
with `build=everything` if you need both the x64 and arm64 apps.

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

The download right after a wait can still answer "Artifact not found", because it asks for the list again. So in
`linux.yml` and `windows.yml` it may fail once: the job then waits until five looks in a row, two seconds apart, show the
artifact, for at most 2 minutes, and downloads it again. If that fails too, the job fails (#17486).
`scripts/ci/artifact-wait.test.mjs` holds every job that waits like this to it.

On `windows-11-arm` the Defender exclusions don't finish when they start with the job, not even in 60 seconds. Repeated
after the engine is ready they take about 30, so those jobs repeat them before they wait for the build.

A release packs each installer once, with full compression, in `Windows GPUI (x64)` and `(arm64)`. Four `Windows GPUI
installer` jobs per CPU then download that `windows-release-<cpu>` artifact, compare it with its `.sha256` and run shards
`1,6,7`, `2`, `5` and `3,4` on it (#16308, #19195). `windows-sign` waits for all eight, so nothing unchecked is signed or
published. `scripts/ci/windows-workflow-overlap.test.mjs` fails when a shard has no job.

`GPUI macOS (native)` runs on 12 vCPU at $0.160/min so every ready pull request stays under 4 minutes (on 6 vCPU it took 246 s median / 295 s max, whereas warm 12-vCPU runs take ~114–140 s plus queue, keeping billed cost roughly neutral per run). The bundle stays on 6 vCPU: in #8593, packaging on 6 vCPU cut median billed units from 108 to 60 and added 0.3 minutes across eight runs per tier.

macOS 27 ships Xcode 27; the Mac and iPhone workflows pin Xcode 27.1 with `DEVELOPER_DIR`. The engine trees live on
Blacksmith sticky disks (`spec/engine/ci.md`). The release jobs move in their own PRs so a release never rides on a
runner change (#8419 moved `checks` and the Linux and Windows feed signing, and dropped `sign` and `intel-sign` to 6 vCPU). Issue #8413 tracks moving the rest.

## The check

`scripts/ci/runners.test.mjs` (run by `node --run test:root`) reads every workflow's jobs and fails when a job runs on
anything but a free GitHub label, unless `BLACKSMITH_ALLOWED` names that workflow, that job and that exact Blacksmith
label. `GITHUB_MAC_JOBS` lists the only jobs that may use GitHub's five Macs. A runner picked by an expression counts as every label it can pick; one it can't read (`${{ inputs.runner }}`, a
matrix with no listed runner, a runner group, `self-hosted`) fails. An allowlist entry whose job is gone or has moved
fails too, so the list only shrinks. Every job that calls `vouch.gate` (one per gated workflow, `engine-ci.yml`'s `vouch` included) must run
on `ubuntu-24.04`, so an unvouched fork PR starts no paid job. Moving a job onto Blacksmith means adding it there with the reason in the commit.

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
- Give Xcode's `COMPILATION_CACHE_LIMIT_SIZE` a unit, such as `3G`. A bare number is bytes, so `512` kept clearing the
  cache while the app and the simulator tests in `mobile-core.yml` were reading it (#17241).
- `core-rs` keeps its Cargo registry and `target` in the Actions cache, keyed by the toolchain and lockfiles.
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
  Blacksmith) both rotate on the Rust source tree. A two-hour window left Clippy rechecking `ardia-state` and
  everything above it on most pull requests, which kept the job over 60 seconds. `macos-lint` sets
  `CARGO_INCREMENTAL=1`: Cargo ignored `profile.dev.package.<crate>.incremental` on the runner, so its caches held no
  incremental state and an `ardia-app` edit took 33 seconds of Clippy instead of 13. `prune-lint` now fails when that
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
- When a test program in `GPUI Windows (x64)` dies with a native code such as `0xC0000409`, `gpui-tests.py` prints
  `CRASHED with`, the reason and the functions each thread was in (#19048). Programs started from Git Bash inherit an error
  mode without crash dumps, so the runner turns them back on; its `DLL not found` dialogs stay off, because they would wait
  for a click. `/DEBUG:SYMTAB` gives the names; without `/DEBUG:NONE` before it, `lld-link` also writes a PDB (179 MB
  for the app). Never upload a dump: it holds the process's whole environment, and anyone can download this repo's artifacts.
- `windows-build` and `windows.yml`'s x64 build compile incrementally, except in a release. On 8 vCPUs an `ardia-state` edit
  rebuilds the tests in 30 seconds instead of 102 and the app in 19 instead of 68. Saves keep the state of the slowest
  crates in `target/windows-incremental`, because `rust-cache-save` deletes every `incremental` folder.
  Package builds compile one unit per crate, so `WINDOWS_INCREMENTAL_UNITS` keeps one; a second is stale (#18024).
  `WINDOWS_TEST_INCREMENTAL_UNITS` keeps two, library and test, plus one for `integration-`.
  A fresh Windows VM writes slowly for its first 10 to 45 seconds, so every extra gigabyte in those caches costs restore time.
  In the test cache, keep the state of the test builds as well as the libraries. It is most of the 3 GB test cache, but without it an
  `ardia-state` edit took 105 to 116 seconds to build on 8 vCPUs instead of 39 to 41, and restoring the older 1 GB cache was only
  about 15 seconds faster (#16548).
  It also keeps `gpui`'s library and test state, about 0.6 GB compressed. On 8 vCPUs a
  one-line `gpui` edit rebuilt the tests in 38 and 95 seconds with it, and in 124 and 131 without (#17417).
- `macos` compiles its tests incrementally too. On 6 vCPUs, three real pull request diffs rebuilt in 60, 62 and 33 seconds
  instead of 100, 106 and 120 (#17133). `stage-macos-incremental` keeps the state of the slowest crates
  (`MACOS_INCREMENTAL_UNITS`) in `target/macos-incremental` and fails when the build left none.
  A cold build of only other crates, such as `ardia-doctor`, stages nothing and saves no cache. It adds 2.2 GB to the compressed
  cache, about 11 seconds to download and unpack. Cargo names incremental units differently, so a cache built without it matches no
  workspace crate: change the cache prefix with the setting. The bundle builds without it, and `prune-bundle` drops the state.
- Pull requests restore the Windows test cache that `main` saved, so a push to `main` that changes shared or Windows code
  runs every Windows test when `main` last saved that cache 30 minutes ago or more (`windows-cache` in
  `gpui.yml`, `--refresh-windows` in `gpui-plan.py`). The age comes from the `gpui-windows-cache-saved` artifact, uploaded after the save. Before that, most pushes skipped Windows. Pull request builds took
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
- `release.yml`'s `build` and `intel-build` do the same for the Mac app (`.github/release/macos-cargo-copy.sh`, #18869): Blacksmith dropped their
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
- On a warm macOS or Windows test build, select `ardia-test-features` alongside the requested packages.
  Focused Windows pushes also need it on a lockfile miss so the next full PR can reuse the saved dependency
  features. Keep fresh tests for packages used only for feature unification when pruning a scoped cache.
  Its manifest contributes dev-dependency features without a library or binary target. Its empty `unify` example needs
  the `harnesses` feature on purpose: without that, every local `ardia-ui` check would build `ardia-app` too (#16558). Focused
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
- `scripts/agent/run` on CI restores the Cargo cache the GPUI workflow saved on `main`: `macos` and `ubuntu` runs are on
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
