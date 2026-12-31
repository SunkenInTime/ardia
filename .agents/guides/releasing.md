# Releasing and Post-Release Checks

Never cut or publish a nightly or stable release unless explicitly requested. Scheduled and background jobs open a PR and stop there for review.

## Two Channels: Nightly and Stable

One app serves both channels (Settings > General picks the channel; nightly users also receive stable updates). On the Mac that app is the GPUI app (`crates/app`) for nightly and, from `0.2.51`, stable alike.

- **Nightly (`<ver>-nightly.<n>`)**: fast iteration. Reproduce, fix, verify, run adjacent tests, and run the quick 7-row perf gate against the previous nightly (`scripts/release/nightly-gate.sh`, ~15 min alongside notarization; a FAIL holds publish unless overridden). Publishes as a GitHub prerelease and never reaches stable users.
- **Stable**: full release verification (~1.5 h): CI's GPUI smoke and update tests against the newest published *stable* (`macos-smoke.sh`: appcast item on the stable channel, Sparkle update, delta or whole zip, data carry-over), then the GPUI stable perf gate against the previous *stable* release (`scripts/perf/desktop/stable-gate.sh`, never against a nightly). The first GPUI stable, `0.2.51`, updates React Native `0.2.50` users: its carry-over is React Native to GPUI and its gate's control needs that release's own bench bundle (`--control-bundle`).
- **Desktop release branches**: the Release workflow on `main` packages GPUI on macOS for both channels; a React Native rollback release (and its smoke test, ratchet and perf gate) is cut from `release/legacy-desktop`.

## Release Flow

Follow `.agents/skills/release/SKILL.md`:

1. Write release notes (style guide in the release-notes folder).
2. Bump `version.env`, record the pinned plugins for `v<version>` in `spec/data/official-plugins-history.json`, then commit and push all three files.
3. Dispatch `.github/workflows/release.yml` with `dry_run=true` to build (`scripts/release/release.sh`), sign, and notarize a release candidate.
   `main` doesn't have to stand still for it: `commit=<40-character SHA>` builds that commit instead of `main`'s newest one ([Releasing an older commit](#releasing-an-older-commit)).
4. Check CI's `macos-smoke`, `macos-smoke-rn` and `gpui-update-smoke` jobs on that candidate (`macos-smoke.sh`), and for a stable run `scripts/perf/desktop/stable-gate.sh` on it.
   Before a stable, also run `node scripts/release/quick-profiles.mjs <candidate Ardia.app> <0.2.52 Ardia.app>` by hand on a Mac with Apple silicon (about 3 minutes). It opens and closes new profiles quickly, which left every page blank in 0.2.52 (#13090). 0.2.52 is the control: if it doesn't hang, a clean candidate proves nothing. Release only on `PASSED`.
5. **Publish the gated commit**: dispatch `release.yml` on `main` with `dry_run=false` and `from_run=<dry-run id>`. It ships that dry run's files and tags the commit they were built from, whatever has merged since. The workflow only runs on `main`, so a `release/<version>` branch can't dispatch it.
6. Keep the perf-gate Mac clear of concurrent builds: the `perflab` lock blocks other timings, not cargo/xcodebuild runs. Check and log `sysctl -n vm.loadavg` every 30 s into the gate output dir so noisy runs are caught.
7. Point the site at the new version (`scripts/release/site-version.mjs <version>`).

### Releasing an older commit

`scripts/release/release-source.sh` picks the commit at the start of `generalized-tests`, and every later job checks out its `source_sha`:

- `commit` must be a full lowercase SHA already on `main`, with green CI of its own, and can't be combined with `from_run` or `windows_signpath`.
- The dry run records it as the artifact `release-source-<sha>`. `promote-source.sh` reads that, because GitHub lists the run under the commit it was dispatched on. A dry run without the artifact was built from the dispatched commit.
- GitHub loads `release.yml` and `_os-*.yml` from the dispatched `main`, while scripts and `.github/actions` come from the release commit. The run stops when the newer workflows call a file that commit doesn't have, and warns when they only differ. Read the warning: a script that exists but takes other arguments isn't caught until it runs.
- `publish` never runs code from a newer `main`. The release commit's `site-version.mjs` edits the data files in a separate worktree of `main`, with Git hooks off, and only that data is pushed. A field that `main` added to `release.json` after the release commit keeps its old value: run `node scripts/release/site-version.mjs --published` on `main` and open a PR with the result.
- A new job in `_os-*.yml` needs `ref: ${{ inputs.ref }}` on its checkout, and one in `release.yml` needs `source_sha` (`tools/checks/invariants/release-builds-one-commit.mjs`).

## Site Deploys, Perf Regressions, and Rollback Controls

- **Site deploys via CI**: `.github/workflows/deploy.yml` auto-deploys `ardia.dev`, `/docs`, dashboard, and telemetry on pushes to `main` touching their paths (~3–4 min). Check `gh run list --workflow Deploy -L 3` and curl the live page rather than deploying locally. Only fall back to `pnpm -C apps/site run deploy` if a release needs the site live while CI is backed up.
- **Release lags when dev doesn't**: before hunting code regressions, diff build settings and packaging first (Cargo profile, LTO, opt level, debug assertions, signing, entitlements, bundled assets). Re-profile at real user scale (~400 tabs/profile, interleaved against control under the `perflab` lock) whenever lag is reported.
- **Symbolication & kill switches**: crash/freeze frame symbolication requires published engine symbols (uploaded automatically by Engine CI via `scripts/publish-engine.sh`, `.github/workflows/maintenance.yml`). App frames need the app's own symbols too: macOS releases ship `Ardia-<v>-symbols.tar.xz` (dSYMs), Linux `Ardia-<v>-linux-<cpu>-symbols.tar.xz` (`.build-id` layout), and Windows `Ardia-<v>-windows-<cpu>-symbols.zip` (`ardia_app_host.pdb` and `ardia_update_verify.pdb` in symstore layout from `scripts/build/windows/app-symbols.mjs`, both gated by its `check` at build time; extract it and add the folder with `.sympath+` in WinDbg/cdb). Emergency kill switches (`ARDIA_SWITCHES`, `platform/killSwitches.ts`) can disable risky paths without shipping a new binary.

Use `scripts/release/version-order.swift` with the Sparkle SDK to check that successive releases sort in ascending order before publishing a feed.
