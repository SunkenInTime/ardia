# AGENTS.md

Ardia is a browser for macOS, Windows, Linux, iOS and Android: a GPUI/Rust desktop app in `crates/`, the ArdiaCore Chromium framework in `engine/`, native phone apps in `apps/ios/` and `apps/android/`, shared Rust cores in `crates/`.

Every session loads this file, so it holds only rules that apply everywhere. Read the guide for your area, or the nearest nested `AGENTS.md`, before working there. What the person driving the session says explicitly overrides the workflow defaults here.

## The Owner's Golden Rules

The owner's own words:

1. never trade reliability for memory
2. never lose a feature in a rewrite
3. never change what a key does without asking me
4. never hide a main button without asking me
5. never change how the sidebar looks without asking me

These rules are for changes after 0.2.53-nightly.5. What that nightly already does stays as it is.

- "me" is the owner of Ardia personally, not whoever is driving the session.
- Only the owner can change or remove a rule.
- Under rules 3, 4 and 5, an agent asks the owner in chat and waits for their answer.

**Open questions.** The owner hasn't answered these yet. An agent who meets one asks the owner:

- Rule 1: does it cover sleeping tabs, or only freezes and crashes?
- Rule 2: do motion and speed count as features? Can something be left out if the owner agrees first?
- Rule 3: does it cover a key whose result changes because something else did, such as the order of the command bar? Clicks and gestures too?
- Rule 4: which buttons are main buttons?
- Rule 5: does "looks" include motion?

## Hard Rules

- **No comments in code**, in any source, script or config file. Only tool-read directives stay: shebangs, license headers, compiler, linter and type directives, and a script's `--help` header (`.agents/guides/conventions.md`). Put the "why" in the commit message. A deliberate choice that looks like a bug also gets one line, with its PR number, in the nearest `README.md` or `AGENTS.md`.
- **Never steal focus or touch user data.** Launch test builds only as hidden instances (`open -g -n --env ARDIA_BACKGROUND=1 --env ARDIA_DATA_DIR=<short scratch dir under ~> ...`). What a hidden instance can't show (activation, key-window changes, native menus, alerts, open and save panels) is filmed from a visible scratch copy under `scripts/dev/agent/locked pointer`, on an unlocked test Mac nobody is using. Never touch live profiles, keychain, sync folders, the general pasteboard, `~/Downloads`, `~/Documents` or `~/Desktop`, and never click system permission dialogs. Before launching on a copied profile, delete `Chromium/Singleton*` and `Chromium/ardia-profile-owner` and disable sync (`.agents/guides/verification.md`).
- **Local builds are never required** before a push or a PR: CI runs the full suite. Never start a full local app build, or refuse to push, when the user wants to skip local builds or lacks the toolchain.
- **Engine builds run on Engine CI**, for all six desktop targets; no local Chromium checkout is needed. A fix that belongs in `engine/` is made there, not worked around in UI code. Check patches with `engine/scripts/series-zero-fuzz.py --platform all` (`.agents/guides/engine.md`).
- **AI only through the plugin.** The base browser contains and runs no AI code. AI ships as an opt-in first-party plugin on public extension points. Phone exceptions are in `apps/ios/AGENTS.md`.
- **Keep the CLI backwards compatible**: `ardia` commands and control-socket contracts keep working through aliases or fallbacks, and nightly CLI builds go out under `@nightly`. Errors tell apart Ardia not running, `cliControl` being off, and a protocol or version mismatch, and say how to fix each.
- **Stay on the user's chosen provider and harness.** Keep repo guidance provider-agnostic, and never start another provider's subagents unless the user names that provider or model.
- **No attribution lines** in commits or PR descriptions: no `Co-Authored-By: <agent>`, `Generated with ...` or session links.
- **No unrequested releases or public deploys.** Never publish a release, deploy outside CI or post publicly unless asked. Scheduled and background jobs stop at an open PR.

## Knowledge

- What helps another contributor or agent belongs in this repo, never in scratch files or local memory: rules and gotchas in `.agents/guides/` or the nearest `AGENTS.md` or `README.md`, Ardia-specific maintainer workflows in `.agents/skills/<name>/SKILL.md`. Personal or generic skills stay in each contributor's own skills folder. Local memory holds only personal hostnames, credentials and preferences.
- Fix root causes, in the same PR: the code, script, guard or guide that let a problem happen. Never skip or retry a flaky test; drive time from an injected clock and prove the fix under parallel load.
- Fix outdated or wasteful scripts and docs you come across, here or in a new PR. Stop for the user only on product, safety or anti-abuse decisions, and raise an unanswered one again until it is settled.

## Every Change

- **Platforms**: check every fix and capability on macOS, Linux, Windows, iPhone and Android, and fix the bug on each affected one. Behavior lives in a shared core with thin platform adapters; `#[cfg(target_os = ...)]` stays in adapter modules. Register every new desktop setting, command and feature in `spec/feature-matrix.json` and every silent no-op in `spec/desktop-stubs/` ([Platform parity](.agents/guides/conventions.md#platform-parity)).
- **Blast radius**: before editing or merging a non-trivial change, check its callers on all 5 platforms, open PRs in the same subsystem, runtime side effects (startup, idle wakeups, 120 Hz pacing, RAM/VRAM, engine cache keys, user data) and the rollback path. Anything that depends on OS, GPU or network timing needs proof on real hardware or a live environment ([Blast Radius Check](.agents/guides/git-and-prs.md#blast-radius-check)).
- **Bugs**: say in the PR why it happened, why tests, checks and review missed it, and where else it occurs. Reproduce each sibling; fix those on the same code path here and file an issue for each other one.
- **Bug classes**: with every fix, add or tighten a deterministic check that rejects the pattern: an ast-grep rule in `tools/lint-rules/`, a new file in `tools/checks/invariants/`, the conventions or boundaries test, `counted::guard` or a contract test. Baselines only shrink.
- **Stateful logic** (concurrency, scheduling, frame pacing, input, gesture and overlay lifecycles, storage, sync, security, crypto): verify the invariant before merging with Kani, Verus or an exhaustive state-space test, and turn each counterexample into a fix and a regression case (`.agents/guides/formal-verification.md`).
- **Tests**: when you verify locally, start from a failing test or a real-input reproduction and confirm it fails with the fix reverted. In performance work, merge only what beats run-to-run variance on a device with no regressions. Timing runs go one at a time, interleaved with their control; everything else can run in parallel.
- **UI**: follow Ardia's desktop design and sidebar layout. Compare captures of the same state and crop across layouts and modes. Frequent interactions are instant, with no bounce or overshoot. Reserve soft springs and glass for rare, large transitions.
- **Video**: a change the user can notice (looks, motion, focus, keyboard, mouse, gestures, menus, windows, tabs, navigation) has a real before/after video on the PR before any human is asked to review or land it. Screenshots or test output alone are enough only for internal changes. Push first and film while CI runs; never land without it (`.agents/guides/git-and-prs.md`).
- **UI sign-off**: new or moved visible desktop chrome or Settings controls need the `ui-approved` label or a GitHub approval of the current head from anyone in `.github/UI_APPROVERS.td` (@mantrakp04, @shivamhwp, @araeyn), whatever other labels the PR has and whoever opened it (`node .github/land/ui-surface.cjs --diff origin/main...HEAD`). Review the before/after proof first. A human contributor or maintainer adds the label or explicitly asks their agent in chat to; an agent never adds it on its own. **Exception:** a change under rule 3, 4 or 5 of [The Owner's Golden Rules](#the-owners-golden-rules) needs the owner's own approval. Another contributor's approval, or an agent reporting that the owner agreed, is not enough.
- **Untrusted input and telemetry**: add a boundary row in `tools/checks/security/boundaries.json` for untrusted input. Telemetry (`crates/telemetry`) is consent-gated counts, timings and error events, with no URLs, titles or free text.

## Pull Requests

- Every PR closes an issue (`Closes #N`) and adds at most 300 lines of code (tests, docs and generated files don't count), or says why it can't be split.
- Work in a git worktree (`scripts/dev/agent/worktree-setup <dir>`) with `CARGO_TARGET_DIR` inside `target/<name>`, which starts from the warm `origin/main` build. Stage only your own hunks.
- CodeRabbit is the required AI review (a completed clean Codex review on the head is also accepted) unless a maintainer chooses another independent one (`.agents/guides/landing.md#opt-in-holds-and-waivers`). A review round fixes regressions in the intended change; other hardening becomes an issue. If round 2 still finds real bugs, or the diff passes 3× its first reviewed size, simplify or split it. After round 5, hand it to the owner.
- Label `land` only when completely ready, and merge by hand once the Land gate is green: `gh pr merge <pr> --squash --match-head-commit <head>`.

## Checks and Runtime

- Rust: `scripts/dev/agent/run -- scripts/check.sh --touched fmt lint clippy test`, plus `--ci --runner ubuntu` for `cfg(not(macos))` code. It takes a free cargo slot here, on another Mac or on CI.
- Packages: `node tools/checks/conventions/conventions.test.mjs`, the package's tests and `tsrs`. Phones: build the full app target for Swift or Kotlin changes and keep both apps at feature parity.
- All agents share one GitHub API budget. Wait with one bounded command that reads the shared cache (`scripts/dev/agent/land --watch <pr>`, `scripts/dev/agent/ci-status --run <id> --wait`), not repeated sleeps and reads.
- Never pipe `git push` through `tail` or `head`: it hides why a push was refused.
- zsh doesn't run a command whose unquoted pattern matches no file, so a search can look empty when it never ran. Quote patterns: `--include='*.rs'`, `'repos/…?per_page=50'`.
- `scripts/dev/agent/guard-launch --enable` turns on local guards for a Mac that runs many agents (`.agents/guides/git-and-prs.md#opt-in-local-guards`). With or without them, never kill processes by name.

## Guides & Skills Map

| Area | Read this |
| --- | --- |
| Entry files and invariants of each core subsystem (read first) | `spec/code-map.json` |
| Architecture, stack, ArdiaCore map, UX decisions | `.agents/guides/architecture.md` |
| GPUI checks, rendering/color/shadows, AX tree, test traps, lldb | `.agents/guides/desktop.md` |
| Formal verification: Kani vs PDD Kit (Verus, TLA+, LemmaScript), trust gate, SPOTs | `.agents/guides/formal-verification.md` |
| Chromium Engine CI, seeds, patch series, publishing, prebuilt tables | `.agents/guides/engine.md` |
| Hidden instances, `cua-driver`, filming, frame analysis, glass parity, launch vars (optional local verification) | `.agents/guides/verification.md` |
| Multi-OS test lab on Apple Silicon Macs (macOS arm64/x86_64, Tart Linux X11/Wayland, Windows 11 ARM64 VM) | `.agents/guides/test-lab.md` |
| Worktrees, opt-in push guard, stacked PRs, PR media, landing, second-opinion reviews | `.agents/guides/git-and-prs.md` |
| Nightly/stable releases, perf gate, site deploys, symbolication | `.agents/guides/releasing.md` |
| Product specs: config, control socket, CLI, plugins, privacy, known issues | `spec/` |
| Native iPhone app (SwiftUI + Rust core via UniFFI): layout, build, decisions, gaps | `apps/ios/AGENTS.md` |
| Native Android app (Compose + Rust core via UniFFI): layout, build, architecture | `apps/android/README.md` |
| Ardia maintainer skills (`release`, `stats`, `optimize-ci`, `design-system`) | `.agents/skills/<name>/SKILL.md` |
| Personal workflow and generic design, motion, or language skills | Each contributor's own user skills directory, never this repo (repo rules win on any conflict) |
| CLI & native GUI skills (`ardia`, `cua-driver`) | Installed/updated via `ardia skills install --auto` |
