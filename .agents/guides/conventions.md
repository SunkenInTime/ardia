# Conventions

How Ardia's code is laid out and written. `tools/checks/conventions/conventions.test.mjs` enforces the repository-wide rules (see
[The check](#the-check)) and `tools/checks/invariants.test.mjs` enforces the GPUI/Rust desktop invariants (new ones: one file each in `tools/checks/invariants/`); the rest is
on review.

## Backwards compatibility: migrations only

The app and its engine ship together (a release bundles its engine; a dev build fetches the prebuilt engine matching
its commit's engine key for its platform, `engine/engine-key.sh --platform macos|linux`), so code never tolerates a
mismatched engine.

- No `respondsToSelector` guards for ArdiaCore's API, no optional `?.()` native calls, no always-true `isAvailable`
  checks, no metadata probes, no aliases for old names, no duplicate overloads. Keep `respondsToSelector` only for
  private AppKit or Chromium classes looked up at runtime.
- What stays: versioned on-disk data migrations (Netnyahoo → Ardia included), the versioned sync payload (a nightly Mac
  syncs with a stable Mac a version behind). The Mac app and its engine bridge build together (`crates/engine`), so
  there is no app/engine version skew to guard; the desktop hosts check theirs through `NATIVE_API_VERSION`.

## Folders and import direction

- **Desktop (`crates/`)**: Rust + GPUI workspace (`crates/app`, `crates/ui`, `crates/state`,
  `crates/theme`, `crates/telemetry`, `crates/profile`, `crates/engine`, `crates/webkit`,
  `crates/sync`, `crates/fs`, `crates/shell`). See `.agents/guides/architecture.md` for the crate map
  and `.agents/skills/design-system/SKILL.md` for desktop UI tokens, surfaces and component rules (enforced by
  `tools/checks/invariants.test.mjs`).
- **Mobile (`apps/ios`, `apps/android`)**: native SwiftUI and Compose apps backed by `crates/mobile`:

```
App.tsx                 entry point
components/ui/          design system: pieces, tokens, motion, wrapped native views
components/<feature>/   browsing, settings, onboarding, …
state/<domain>/         tabs, windows, profiles, bookmarks, history, settings, sync, …
platform/               the only code that calls native modules
lib/                    pure helpers: url, color, time, keys
```

| From | May import |
| --- | --- |
| `components/<feature>` | `components/*`, `state`, `lib` |
| `components/ui` | `components/ui`, `lib` |
| `state` | `state`, `platform`, `lib` |
| `platform` | `platform`, `lib` |
| `lib` | `lib` (nothing else in the app) |

Only `platform/` imports native packages or `expo-modules-core`; `components/ui/` may wrap native views. Components
never import `platform/` or call native functions directly — they call actions in `state/`.

## Platform parity

`node tools/checks/parity-check.mjs` (Conventions CI) enforces all of this.

- Every desktop setting (`crates/state/src/settings.rs`), command (`crates/state/src/commands.rs`) and domain
  feature is exposed on mobile or registered in `spec/feature-matrix.json` as `shared`, `implemented`,
  `desktop-only:<reason>` or `tracked:#N`.
- The matrix has separate `macos`, `windows` and `linux` columns. Claim an OS only when the item really works there. Use
  `tracked:#N` with an open issue for anything missing, partial or silent, and `not-applicable:<reason>` when the OS can't
  offer it.
- List the engine ops and adapters an item can't work without under `needs` (`op:tab.callPage`, `stub:<module>#<symbol>`),
  so claiming an OS that refuses or stubs one fails the check.
- Every function or constant that Linux or Windows builds, macOS doesn't, and that does nothing is listed in its own
  `spec/desktop-stubs/<module>.json`, whatever its file is called, as `tracked:#N` (an issue about that gap, never one from
  `scripts/umbrella-issues.json`) or `desktop-only:<reason>`. Implement a stub on Linux and Windows and delete its entry:
  these baselines only shrink.
- Shared logic lives in one core (`crates/browsing`, `crates/omnibox`, `crates/mobile`). A raw
  `target_os` split outside an adapter file fails the `os-split-outside-adapter` ast-grep rule.

## UI and motion

- **Tokens and shared roles**: desktop colours, spacing, radii, typography and shadows live in
  `crates/theme/src/tokens.rs` (see `.agents/skills/design-system/SKILL.md`); never hard-code raw surface
  whites or duplicate colour roles (`tools/checks/invariants.test.mjs` enforces this in `crates/ui`).
- **Motion by frequency of use**: high-frequency interactions (tab rows, pinned tiles, folders/groups, toolbar buttons,
  menus, the command bar, tab switches) stay instant and snappy with zero bounce, squish or overshoot; rare larger
  transitions (sidebar open/close, onboarding, sheets) may use soft springs and glass. Motion tests step an injected
  clock rather than wall-clock sleeps (`tools/checks/invariants.test.mjs`).

## Saved documents

Desktop persistence lives in `crates/state` (with schema-versioned JSON documents and atomic durability).

- Every persisted JSON document carries a schema version (`version`, except `sync.json` which uses `v` and
  `ardia-cli.json` which uses `schemaVersion`). A shape change bumps the version and adds a migration step rather than
  branching on shape.
- **Session safety and backups**: a damaged, empty, unreadable or partly dropped `session.json` or `downloads.json` is
  never overwritten until its raw bytes have been copied aside (`<name>-unreadable-<ms>-<n>.json`) and synced to disk.
  Writes wait until that copy lands. A document saved through `documents.rs` keeps the new copy and up to 2 older ones.
  Downloads and the bookmarks cache share a 64 MiB limit for loading, checking the previous version and saving.
  A larger save leaves the previous file in place and returns the same skipped-write result as a newer version.
  Recovery, also from a missing `session.json` (#15861), falls back to immutable numbered backups (`session-backup-<n>.json` daily,
  `session-premigration-<n>.json` before migrations from source versions below `WRITTEN_SESSION_VERSION` (11), per
  `crates/state/src/persistence/session.rs`), keeping the 7 newest daily backups and 3 newest pre-migration
  snapshots without pruning during recovery.
- **Rollback safety**: a `session.json` newer than the running build is never overwritten; the older build writes
  `session-older-build-v<version>.json` instead (#3309). The GPUI app stamps `session.json` with
  `WRITTEN_SESSION_VERSION` (11, the newest version the legacy React Native app reads), keeping new fields additive so
  migrations above the written version are no-ops on documents this build wrote (#8689).
  `crates/state/tests/integration/react_native_rollback.rs` covers the round trip on every PR.
- **Sealed sync files**: `sync-state.nns` and `sync-journal-<n>.nns` carry their own internal `version` inside the
  sealed JSON, separate from `sync.json`'s `v`.
- **Out of scope**: regenerated `config-schema/*.json` (`spec/config.md`), Keychain token JSON, logs, bench results,
  test fixtures and one-shot legacy import inputs.

## Workspaces

- Two pnpm workspaces. The root workspace (`pnpm-workspace.yaml`) holds `spec/data`; the
  desktop app is Rust (`crates/`, Cargo), and native iPhone (`apps/ios`) and Android (`apps/android`) link the shared Rust mobile core (`crates/mobile`). TypeScript packages share `@ardia/core`
  linked into the phone.
- A package belongs to one workspace, never both. Install each from its own root under `scripts/dev/agent/locked pod`.

## Files

- In TypeScript packages (`packages/*/src`), components are `PascalCase.tsx`, other
  modules are `camelCase.ts`, and platform twins add their suffix (`.macos`, `.ios`, `.windows`, `.linux`, `.win`,
  `.mac`, `.desktop`, `.web`, `.native`).
- At most 400 lines per TS/TSX file (`packages/*/src`), 600 per native file (`crates/**/*.rs`,
  `mobile/shared` for Android's Kotlin and Java, `engine/core/src`,
  `engine/chromium/src`). Tests, fixtures and generated files are exempt, and so are
  the page scripts, `crates/engine/src/page_script.js` (the Mac app's) and `engine/ios/page_script.js`
  (the Linux engine's copy), each injected as one closure into every frame so its helpers share builtins captured
  before page code runs.
- One type per native file, named after it.
- No comments (`AGENTS.md` › Hard rules), in any source, script or config file the repository owns, including comments
  inside injected page JS and shader source held in strings. Allowed: license headers, shebangs, tool directives
  (`@ts-expect-error`, `eslint-disable`, `#pragma`, `swiftlint:`, `nogncheck`, `NOLINT`, `/// <reference`,
  `# shellcheck`, `# noqa`, `# type:`, `# yaml-language-server:`, `# syntax=`, `#Requires`, a lone `/** @type {…} */`),
  and the header a script prints as its `--help` (next to a `help`, `usage`, `-h` or `exit 64`): always the
  contiguous comment block at the top of the file, and only the part of it that a `sed -n 'A,Bp' "$0"` or
  `head -n N "$0"` prints, that an `awk … "$0"` or `step-guard.sh` prints, that a script reading itself
  (`readFileSync(… import.meta.url)`) splits and strips of `//` before printing, a Python module docstring the script uses
  as `__doc__`, and PowerShell comment-based help (`.SYNOPSIS`). Rust attributes (`#[…]`) aren't comments; Python
  docstrings and Rust `///` doc comments are.
- **Shell scripts that run on a Mac** get bash 3.2. There, replacing or cutting text of any length with `${text//a/b}`,
  `${text#./}` or `${text%%;*}` takes far longer as the text grows: 109 seconds for a 13,656 character command (#18750). Use
  `tr` or `awk` for text without a known small size. Matching it with `=~` or `==` is fast.

## Names

- App-side ObjC classes and their files are `Ardia<Thing>`; Swift types use plain names (the module namespaces them).
- The engine's exported ObjC API is `ArdiaCore*`; engine C/C++ is `ac_*`.
- No `Cef*`/`CEF`/`cef` names, no `AC*` or app-side `ArdiaCore*` classes outside the engine.
- No `Netnyahoo` or `NN*` names outside migration code (`LegacyMigration.swift`, `legacy.ts`, `*Migration.swift`,
  `*migrations.ts`).

## Translation layer (GPUI ↔ ArdiaCore ↔ `ac_*`)

- **Typed commands vs. named engine services:**
  - Typed commands (`TabCommand`, `WindowCommand`, `ProfileCommand`, `GlobalCommand` in `crates/engine/src/commands.rs`)
    dispatch through `BrowserEngine`: on macOS, `crates/engine/src/macos/mod.rs` sends serialized ops through
    `crates/engine/src/macos/bridge.mm`; on Linux/Windows, `crates/engine/src/desktop.rs` translates tab
    commands (for example `TabCommand::LoadUrl` via `tab_method`) into `tab.call` host requests or dedicated desktop ops.
  - Named `ac_*` services (`crates/engine/src/services.rs`) dispatch separately through `call_service` /
    `call_service_raw` / `call_service_secret` (`crates/engine/src/abi.rs` on macOS,
    `crates/engine/src/desktop.rs` on Linux/Windows). Secret-bearing services and views keep dedicated entry points.
- **Error boundary (`EngineError`):** Rust-side engine calls use `EngineError` / `EngineResult<T>`
  (`crates/engine/src/error.rs`: `BadArgument`, `UnknownTab`/`UnknownWindow`/`UnknownProfile`, `Unsupported`,
  `MissingService`, `Service { service, message }`, `BadReply`, `Cancelled`, `Failed`, etc.). Expected absent or refused
  answers belong in the return type (`Option<…>`, `bool`, empty `Vec`) rather than `Err`. Distinguish synchronous errors
  from host callback failures: `sync` and `Reply<T>` calls surface `EngineError` to the caller, whereas fire-and-forget
  desktop requests such as `tab.call` via `fire` (`crates/engine/src/desktop.rs`) return `Ok(())` once dispatched
  on the owner thread and log host callback failures asynchronously instead of failing the caller.
- **One event channel per module.** Event names are `domain.event` (`crates/engine/src/events.rs`); payloads are
  parsed once.
- **IDs at the API surface** are `tabId` (the app's string), `windowId` and `profileId`. Browser ids, transfer keys,
  adopt ids and Chrome's int tab ids stay internal, resolved by one native registry. Per-tab operations live on the
  tab's API.
- **One authority per rule:** the engine's off-the-record flag alone decides private profiles; one helper builds
  profile directory names.

## Environment variables

Read once, in one place: the GPUI app reads the environment at start in `crates/app/src/cli/mod.rs` (`LaunchConfig`).
No `getenv`, `ProcessInfo…environment`, `base::Environment` or `process.env` anywhere else in app or engine code
(scripts and tests outside the app runtime are free to). The engine reads command-line switches, never the environment:
the app passes `--ardia-test=<list>`, `--ardia-trace=<list>`, `--ardia-switches=<list>` and
`--ardia-<instance key>=<value>` to `ChromeMain`.

Four engine lines are exempt, by file and exact line (`ENGINE_ENV_READS` in `tools/checks/conventions/conventions.test.mjs`);
any other read in those files still counts:

| File | Read | Why |
| --- | --- | --- |
| `engine/core/src/ardia/core/ac_main_delegate.cc` | `base::Environment` in `EnvironmentThatOpensTheProfile` and `KeepRealProfileClosed` (2 lines, 3 reads) | The profile gate checks for `SSLKEYLOGFILE` and unsets it outside a mock-keychain instance, so nothing records the TLS keys of the real profile. It guards against the environment, so it has to read it. |
| `engine/chromium/src/chrome/browser/ardia/ac_ipc_host.cc` | `base::Environment` for `ARDIA_ENGINE_EPOCH` and, on Windows, `ARDIA_ENGINE_PIPE` | The out-of-process shell names the engine's epoch and pipes there (`crates/engine-ipc/src/process.rs`, `process/windows.rs`), where the reference engine reads it too. |
| `engine/chromium/src/chrome/browser/ardia/ac_scripts_policy.cc` | `getenv("HOME")` | Expands `~` in a user script path the way the shell does. |

| Variable | Value | What it does |
| --- | --- | --- |
| `ARDIA_DATA_DIR` | path | The instance's data directory |
| `ARDIA_BACKGROUND` | `1` | Hidden instance: never activates, windows sit behind the owner's |
| `ARDIA_ENGINE_EPOCH` | number above 0 | Set by the shell for an engine it starts out of process; the engine puts it in every message |
| `ARDIA_ENGINE_PIPE` | pipe name | Windows: set by the shell for an engine it starts out of process; the engine opens `<name>-commands` and `<name>-events` |
| `ARDIA_REMOTE_DEBUGGING_PORT` | port | CDP port |
| `ARDIA_INSTANCE` | `key=value,…` | The few other instance settings (downloads dir, update feed, extra Chromium switches, …) |
| `ARDIA_TAB_FREEZING` | `off` | macOS only: background tabs stop freezing, as `InfiniteTabsFreezing` (on by default in the Helium engine) goes into `--disable-features` (`crates/engine/src/launch.rs`). Hosted Linux and Windows start Chromium before the app and set its features natively (`ac_main_delegate.cc`, `engine/windows/src/ardia/win/main.cc`), so the variable does nothing there |
| `ARDIA_SWITCHES` | `name=on,…` | Feature switch and experiment overrides (`.agents/guides/kill-switches.md`) |
| `ARDIA_CORE_DUMPS` | `full` | Linux only: page, GPU and helper processes keep their memory in the system's core dumps ([linux-port.md](../../scripts/build/linux/linux-port.md#telemetry), Core dumps) |
| `ARDIA_TRACE` | `pip,visibility,…` | Trace logging per area |
| `ARDIA_TEST` | `keychain=file,reauth=granted,…` | All test fakes and fixtures |
| `ARDIA_FEEDBACK_URL` | URL | Where Report a Problem sends (`https://ardia.dev/api/feedback` otherwise); the `ardia` CLI reads the same variable (`spec/feedback.md`) |

- `ARDIA_TEST` and `ARDIA_TRACE` work only in a test instance (not signed for distribution, a scratch data dir, the
  mock keychain); a release build ignores them and logs that once. CDP, argv and extra switches reach Chrome only with
  the mock keychain.
- On Windows the engine's test gate (`engine/windows/src/ardia/win/test_gate.cc`) decides. Windows builds aren't signed,
  so a test instance there is an absolute scratch `ARDIA_DATA_DIR` that isn't, inside or around the real profile
  folders (compared by final path) and an `Ardia.test-build` marker beside `Ardia.exe`, which only test harnesses
  write and no installer ships. The test-only `ARDIA_INSTANCE` keys need it too
  (`scripts/build/windows/windows.md` › Test instances).
- An experiment ends by keeping the winning path and deleting the other branch and its toggle.

## The check

`tools/checks/conventions/conventions.test.mjs` runs via `node tools/checks/conventions/conventions.test.mjs` in
`.github/workflows/ci.yml` on every pull request and push to `main` (plain `node`, no install, no paths
filter), alongside `tools/checks/invariants.test.mjs` for GPUI/Rust invariants. Every rule above `comments` covers
`packages/*/{src,ios}` and `engine/{ardiacore,chromium}/src`. `comments`, `bare-sleep`, `bash-rc`,
`exit-output`, `process-exit`, `mkdir-lock`, `mktemp-cd` and `expiring-skip` cover every file git tracks in a language the scanners read
(`tools/checks/conventions/scanners.mjs` and `tools/checks/conventions/houseRules.mjs`): JS/TS (and
`tsconfig*.json`), Swift, C/C++/Objective-C/Mojo/Java, Kotlin and Gradle, Rust, CSS, shell (by extension or shebang),
PowerShell, Python, YAML (in a workflow or `action.yml`, `run:` as the shell that step uses and an
`actions/github-script` `script:` as JS; elsewhere a block scalar is text), TOML, GN, Ruby (`Podfile`, `.podspec`),
Dockerfiles, HTML, Astro and XML. Left out: `node_modules`, lockfiles, `gradlew`, `fixtures/` folders outside the
scopes above, any folder holding its own `LICENSE` or `COPYING` (a third-party copy), and files whose first lines say
they are generated. Outside the first scope, JS held in strings isn't scanned: there, those strings are test fixtures.
The suite also verifies that backticked repository paths under `crates/`, `scripts/`, `apps/`, `packages/`, `engine/`,
`spec/`, `infra/`, `extras/`, `packaging/`, `tools/`, `.agents/`, `.github/` and `third_party/gpui/` in
`AGENTS.md` (root and nested) and `.agents/guides/*.md` exist in the repository (skipping globs including `*`, `?` and
`[…]`, placeholders, ellipses, fenced code blocks and `scripts/.notary.env`).
It fails when no other tracked file names a script under `scripts/` (`tools/checks/conventions/unusedScripts.mjs`):
delete the script, or write in a guide or README when to run it. Tests and `tools/checks/invariants/` are found by folder,
so they don't count, and neither do files without an extension or data files.

The CLI snapshot from `ardia-browser/plugins` at `aa7a51790c7d7c60d912dc0530d80fb6121e2cbb` retains its upstream timing, process exit and temporary directory conventions. The scanner verifies each path and Git blob against the imported tree. New and modified files must meet all local rules, and a missing tree enables every check.

| Rule | What it counts |
| --- | --- |
| `native-loops` | `Animated.loop(` around `Animated.sequence(`, `parallel(` or `stagger(` in React Native packages: JS restarts every leg and macOS/iOS starts a new display link each time |
| `size` | a file over its line cap |
| `env` | an environment read outside the launch config and the three exempt engine lines |
| `naming` | a `Cef`, `AC*`/app-side `ArdiaCore*`, `Netnyahoo` or `NN*` name |
| `comments` | a comment that isn't a license header or tool directive |
| `file-names` | a file name breaking the PascalCase/camelCase rule |
| `bare-sleep` | a sleep that no loop bounds by a count or a deadline: `sleep N` in shell (and in a workflow's `run:` block), `Start-Sleep`, `time.sleep`/`asyncio.sleep`, and in JS tests `await sleep(…)`, `await new Promise((r) => setTimeout(r, N))`, `timers/promises`' `setTimeout` or a local helper that waits its argument. A sleep inside a `for … in`/`for … of` loop, a loop whose header reads a deadline (`deadline`, `SECONDS`, `Date.now()`, `time.monotonic()`, `attempts`, …) or compares a counter that the loop's update clause or body advances, or a loop whose body reads one on a line that breaks, exits, returns or throws, is a bounded poll and doesn't count (`for ((;;))` and `while true` with no such line are open-ended); in JS a zero delay (`await sleep(0)`, `setTimeout(r, 0)`) is a tick, not a wait, and doesn't count. Wait on the condition instead: `scripts/dev/agent/await` in shell, a deadline loop elsewhere. `scripts/dev/agent/await` itself and `infra/` (services, whose sleep is a schedule) are exempt |
| `bash-rc` | in a JS test, a `spawnSync`/`spawn`/`execFileSync`/`execFile` of `bash` whose `env` is an inline literal with no spread, without `"--norc"`. Node hands the child a socket for stdin and a bare `env` drops `SHLVL`, so bash sources `~/.bashrc` (the runner's, through the password database when `HOME` is unset), whose output lands in the test's stderr: a macOS runner's `brew shellenv` printed `Error: $HOME must be set to run brew.` and failed a release |
| `exit-output` | in a JS test, a child process whose stdout or stderr the test collects (`+=` in a `data` listener) and whose end the function that starts it waits for only as `exit`. Node can emit `exit` before the last output has been read, so under load the message under test is missing (#16938). Wait for `close`; a test that must not wait for a grandchild holding the pipe keeps `exit` beside it for the status alone |
| `process-exit` | `process.exit(` in JS outside tests, also in Node code a shell script or a workflow's `run:` block holds. In Node 24 it can freeze the process for good (nodejs/node#66171, #19083), so set `process.exitCode`, return, and let Node end by itself; close servers, timers and child processes first. A script that may be stopped while a browser or server still runs calls `endSoon(code)` from `scripts/lib/end-soon.mjs`, which gives it 5 s to end by itself and is the one file that may call `process.exit(`. Remove the rule once every Node 24 in use has Node's fix |
| `mkdir-lock` | in shell (and a workflow's `run:` block, and any script string a `bash -c`/`sh -c` runs, inline or through the variable it was assigned to), a `mkdir` without `-p` used as the condition of `if`, `elif`, `while` or `until`, or silenced with `2>/dev/null` and followed by `&&` or `||` (other than `|| true`/`|| :`): a lock directory that only its holder's trap removes, so a SIGKILLed or powered-off holder leaves it behind and every later caller waits on it or fails until someone removes it by hand (#12140, #12194, #12208). Take a kernel lock that dies with its holder instead: `scripts/dev/agent/locked`, or `lockf -k` on macOS and `flock` on Linux around the critical command. A lock held for a whole session (`scripts/build/dev-hot`) is an `flock` on a shell fd, opened on a file in a folder only the caller writes (never shared `/tmp`, where another user can plant a symlink), opened with `O_NOFOLLOW`, never unlinked and written only through that fd, with `N<&-` on every long-lived child so nothing outlives the shell holding it |
| `mktemp-cd` | in shell (as for `mkdir-lock`), a `cd` or `pushd` straight into the output of `mktemp`: if `mktemp` fails, `cd ""` stays in the current folder, and a clean-up that deletes "the work folder" deletes the checkout (#14590). Make the folder first, stop if that fails, then resolve it: `made="$(mktemp -d …)" \|\| exit 1`, `work="$(cd "${made:?}" && pwd -P)" \|\| exit 1`, then set the trap. The clean-up deletes only a folder whose name starts with the script's own prefix |
| `test-folder` | in `scripts/release/*.test.mjs`, a direct `mkdtempSync` or `mkdtemp`: such folders pile up on shared and developers' Macs (#14622). `testFolder(prefix, parent)` from `scripts/lib/test-folder.mjs` deletes them when the test file ends, unless `ARDIA_KEEP_TEST_FOLDERS=1` |
| `expiring-skip` | an unconditional skip, `todo`, quarantine or accepted risk without an owner and an expiry (below), or any `.only`; a passed expiry only warns |

`tools/checks/conventions/conventions-baseline.json` lists the violations that existed when the rules arrived, as
`rule → file → count`. Since 2026-10-26 the original rules hold everywhere but for a few `size` and `naming`
entries; `comments`, `bare-sleep` and `expiring-skip` carry the debt the repository-wide scan found when they
arrived, to be paid down file by file. It stays a ratchet: the test fails on any violation beyond the baseline, and on
any baseline entry higher than what the file has now, so fixes must lower their entries.

- `node tools/checks/conventions/conventions.test.mjs --report` prints every violation grouped per rule, and the difference
  from the baseline (`--from-head` to scan HEAD instead of the working tree).
- To update the baseline, stage your own hunks, then run
  `node tools/checks/conventions/conventions.test.mjs --write-baseline` (it scans the git index, so unstaged work stays out;
  check `git diff --cached --stat` lists only your files first, or use `--from-head` to scan HEAD) and commit the
  baseline with your change. It refuses to write when a rule's total grows. Moving or renaming a file moves its entries
  under the new path.
- Never add violations to the baseline by hand. `--force` overrides the refusal and needs the owner's OK.
- The baseline counts per file and rule, so swapping one baselined violation for another of the same rule in the
  same file passes. Fingerprinting each violation would close that, at the cost of a baseline that churns with every
  edit near a violation; review catches a swap, and the count can only go down.
- `--show <path>…` prints each comment the check counts in those files, with its line.

### Skips and accepted risks carry an expiry

A test that is skipped or marked `todo` whatever the machine, a quarantined case and an accepted risk each carry an
owner and a date, in this form:

- A test's reason: `@<github login> until <YYYY-MM-DD>: <why, with the issue>`. In `node:test`, the options form
  `test("…", { todo: "@mantrakp04 until 2027-01-31: C5 open, #3569" }, fn)` (also `skip:`, quoted or not, or a
  `const` holding the string; only the options object passed straight to `test`, `it`, `describe`, `suite` or
  `context` counts); `skip()`, `todo()` and `only()` imported from `node:test`, `test.skip(`,
  `test.todo(`, `describe.skip(` and `skip: true` have no place for it and count. Python `@unittest.skip("…")`,
  `@pytest.mark.skip(reason="…")` and an unconditional `@pytest.mark.xfail(reason="…")`, Swift Testing
  `.disabled("…")`, JUnit `@Ignore("…")`/`@Disabled("…")` and Rust `#[ignore = "…"]` take the same string.
- An accepted-risk list entry (`ACCEPTED_RISK_LISTS` in `tools/checks/conventions/houseRules.mjs`):
  `"owner": "@<login>", "expires": "<YYYY-MM-DD>"`.
- A skip on a condition (`{ skip: !onMac && "needs a Mac" }`, `skipIf`, `.disabled(if:)`, `t.skip()` inside a test)
  names an environment, not a debt, and needs neither. `.only` never belongs in a commit.

A missing owner or date counts against the baseline like any rule. A claimed date that isn't one (`until 2099-02-30`,
`"expires": "soon"`) and any `.only` fail the check outright, baseline or not. A date that has passed (UTC) only
warns, so the calendar never breaks an unrelated pull request: the check prints a `::warning` annotation for it (a
diagnostic under `node tools/checks/conventions/conventions.test.mjs`) and passes. Fix the case, or move the date with the
owner's OK. `--expired` runs only this part (`--summary <file>` appends a Markdown list), and
`.github/workflows/maintenance.yml` runs it every Monday and shows the lapsed dates in the run's summary.
