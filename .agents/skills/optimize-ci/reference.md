# CI Optimization Reference

## Runner pricing & specs

Blacksmith bills per started minute (`ceil(seconds / 60)`), with a 3,000 base-unit/month free tier (`$12/mo`; 1 base unit = 2-vCPU Linux x64 = `$0.004/min`).

| Runner label | Tier | Rate ($/min) | Base units/min | Notes |
| --- | --- | ---: | ---: | --- |
| `ubuntu-24.04` | GitHub free (4 vCPU, 16 GB) | `$0.000` | 0 | Short jobs only: gates, scopes, bots, verdicts & every vouch gate (shared org concurrency cap) |
| `ubuntu-24.04-arm` | GitHub free (4 vCPU, 16 GB) | `$0.000` | 0 | Lightweight native ARM64 checks |
| `windows-latest` | GitHub free (4 vCPU, 16 GB) | `$0.000` | 0 | `windows.yml` packaging, smoke and installer checks, `core-rs`, `agent-check` `windows-latest` runs, Defender active |
| `windows-11-arm` | GitHub free (4 vCPU, 16 GB) | `$0.000` | 0 | Native Windows ARM64 installer verification, three jobs per release |
| `macos-26` | GitHub free (M1, 3 vCPU, 7 GB) | `$0.000` | 0 | `release.yml` signing/appcast/smoke/invariants and `macos-tests (signed)`, `ios-release.yml` upload, pinned `agent-check` runs (5 concurrent org macOS limit) |
| `blacksmith-2vcpu-ubuntu-2404` | Paid Linux x64 (2 vCPU) | `$0.004` | 1 | `engine-ci.yml` `keepalive` sticky-disk mount |
| `blacksmith-4vcpu-ubuntu-2404` | Paid Linux x64 (4 vCPU) | `$0.008` | 2 | GPUI Linux shards, engine fixtures, Kani, Verus, `rust.yml` & `mobile-core.yml` `rust` & `android-engine`, `GPUI lint (Linux)` and `(Windows)` |
| `blacksmith-8vcpu-ubuntu-2404` | Paid Linux x64 (8 vCPU) | `$0.016` | 4 | `agent-check` Ubuntu runs (the `--ci` default), unversioned `Linux GPUI (x64)` `ci-package`, `Linux GPUI verify (x64)` & `install`, `deploy.yml` `docs` & `dashboard`, `deploy-site.yml` `build` |
| `blacksmith-16vcpu-ubuntu-2404` | Paid Linux x64 (16 vCPU) | `$0.032` | 8 | `GPUI Linux (x64) build`, versioned `Linux GPUI (x64)` releases, Android release, `mobile-core.yml` `android` |
| `blacksmith-32vcpu-ubuntu-2404` | Paid Linux x64 (32 vCPU) | `$0.064` | 16 | Chromium `engine-ci.yml` / `engine-seed-tree.yml` / `engine-pgo.yml` / `engine-series-base.yml` |
| `blacksmith-8vcpu-ubuntu-2404-arm` | Paid Linux arm64 (8 vCPU) | `$0.010` | 2.5 | `Linux GPUI verify (arm64)` |
| `blacksmith-16vcpu-ubuntu-2404-arm` | Paid Linux arm64 (16 vCPU) | `$0.020` | 5 | `Linux GPUI (arm64)` |
| `blacksmith-32vcpu-ubuntu-2404-arm` | Paid Linux arm64 (32 vCPU) | `$0.040` | 10 | Available if ARM64 compile becomes CPU-bound |
| `blacksmith-8vcpu-windows-2025` | Paid Windows x64 (8 vCPU) | `$0.032` | 8 | `agent-check` `windows` runs |
| `blacksmith-16vcpu-windows-2025` | Paid Windows x64 (16 vCPU) | `$0.064` | 16 | `GPUI Windows (x64)` (build and tests), `Windows GPUI (x64 build)` & `(arm64 build)`; elsewhere only when Rust compile dominates >70% of job wall time |
| `blacksmith-6vcpu-macos-27` | Paid macOS 27 (6 vCPU) | `$0.080` | 20 | `agent-check` macOS runs, `GPUI lint (macOS)`, `core-rs` macOS, `GPUI macOS (native)` & `bundle`, iOS release, `mobile-core.yml` `ardia-ui`, `release.yml` `intel-launch` & `macos-tests` |
| `blacksmith-12vcpu-macos-27` | Paid macOS 27 (12 vCPU) | `$0.160` | 40 | Release builds, `mobile-core.yml` `xcframework`, Engine CI macOS (`engine-ci.yml` `pr-mac` & `main-mac`, `engine-pgo.yml`, `engine-seed-mac.yml`, `engine-series-base.yml`) |

Blacksmith also supports `;scheduling=flex` (40% discount, up to 24h queue) for non-urgent background jobs only.

## Workflow-to-test map

Whenever you modify a workflow or CI script, run and update the matching tests:

| Area modified | Tests to run & keep aligned |
| --- | --- |
| Any runner label (`runs-on`) | `scripts/ci/runners.test.mjs`, `scripts/ci/workflow-paths.test.mjs`, `.agents/guides/ci-runners.md`, `.agents/guides/testing.md` |
| `.github/workflows/gpui.yml`, `scripts/ci/gpui-plan.py`, `scripts/ci/gpui-tests.py` | `scripts/ci/gpui-tests.test.py`, `scripts/ci/workflow-paths.test.mjs` |
| `.github/workflows/linux.yml`, `.github/workflows/windows.yml` | `scripts/ci/workflow-paths.test.mjs`, `scripts/ci/gpui-tests.test.py` |
| `.github/workflows/mobile-core.yml`, `.github/workflows/checks.yml`, `.github/workflows/rust.yml` | `scripts/ci/workflow-paths.test.mjs`, `scripts/ci/runners.test.mjs` |
| `.github/actions/rust-env/**`, `scripts/ci/metal-toolchain.sh` | `scripts/ci/metal-toolchain.test.mjs`, `scripts/ci/cache-trust.test.mjs` |
| `.github/workflows/caches.yml` or any `actions/cache/save` | `scripts/ci/prune-caches.test.mjs`, `scripts/ci/cache-trust.test.mjs` |
| `.github/workflows/deploy.yml`, `.github/workflows/deploy-site.yml`, `infra/{docs,dashboard}/**`, `infra/lib.sh` | `scripts/ci/infra-deploy.test.mjs`, `scripts/release/site-version.test.mjs`, `scripts/ci/workflow-paths.test.mjs` |
| `.github/workflows/land.yml` or privileged workflows | `.github/land/gate.test.cjs` |
| Any modified file | `apps/browser/src/conventions.test.mjs` |
