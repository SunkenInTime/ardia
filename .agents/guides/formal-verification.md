# Formal verification

Ardia proves invariants with four tools. Pick by what the property needs, and keep the proof next to the code it covers.

| Tool | Proves | Use it for | Lives in | CI |
| --- | --- | --- | --- | --- |
| Kani (`cargo kani`) | Every input up to a bound, by model checking the real Rust | Parsers, byte layouts, crypto plumbing, loops with a small bound, interleavings you can enumerate | `#[cfg(kani)] #[kani::proof]` harnesses: `crates/state/README.md` + `proofs/`, `spec/engine/kani.md` + per-crate `src/proofs/` | `.github/workflows/verify-formal.yml`: every proof nightly, and the suites a pull request can affect |
| Verus via PDD Kit | Every input, by deductive proof of `requires`/`ensures` on the function that ships | Total orders, monotonic clocks, merge rules, arithmetic bounds, state machines whose invariant must hold after any sequence of steps | Inside `verus! { … }` in the crate's own source | `.github/workflows/verify-formal.yml` |
| TLA+ via PDD Kit (`tla` skill) | Every interleaving of a model | Protocols across devices, processes or tabs (sync rounds, engine IPC, retries) where no single function holds the invariant | A model beside the protocol's source | Not gated yet |
| LemmaScript via PDD Kit | TypeScript `//@` contracts proved in Lean | Pure TypeScript cores in `packages/` | Not set up yet; run `pdd-kit tool lemmascript knowledge` first | Not gated yet |

Use deterministic exhaustive `cargo test` loops and `ast-grep` rules in `tools/lint-rules/` alongside all of them: tests run the real code on every platform, and rules stop a bug class from coming back.

## Kani suites

`scripts/ci/kani-suites.json` lists the suites: a workspace package, a proof crate or a standalone file each. Install Kani once with `cargo install --locked --version 0.68.0 kani-verifier && cargo kani setup`, then:

```sh
node scripts/ci/kani.mjs check
node scripts/ci/kani.mjs list
node scripts/ci/kani.mjs run app --harness placement
```

- `check` follows each suite's modules the way rustc does and fails when a `kani::proof` is in no suite. `run` fails unless Kani verified exactly the proofs the sources declare, so one hidden behind a `cfg` can't go unnoticed.
- A slow package, proof crate or file can be divided: a suite with `proofs` runs only the ones it names, and the suite for the same target without `proofs` runs every other one, so a new proof always lands somewhere. Each part compiles the package again, about 2.5 minutes with setup for `state`. When a single proof is too slow, measure before dividing its cases: two halves of a 306 s zoom proof took about 390 s each. Use `cargo kani --output-format regular` to see which loops unwind and compare `Runtime Symex` with the sum of the `Runtime Solver` lines. A checker that walks a fixture array with `iter().flatten()` unwinds that adapter's inner loops at every step, and a plain `for` with `let … else` took one proof from 174 s to 26 s. A fixture array with room the steps can never fill costs the same way: size it with `if cfg!(kani)` to one more than the steps can use, and assert that bound beside the proof (#16291). Cloning a large fixture that the proof could move took another from 13 s to 95 s: move it, and prove the clone in its own harness. Dropping two such fixtures at the end took 60 s more: `std::mem::forget` them where another proof already drops one (#16549). If a proof has no symbolic values, walk every case in `cargo test` instead.
- If solving dominates, compare solvers before splitting the proof. Alternate `--solver cadical` and `--solver minisat` on the same harness and machine. These flags override the harness attribute. Compare time, peak memory and the checks each solver proves. If MiniSat consistently helps, set `#[kani::solver(minisat)]` on that harness alone. Try this for floating-point arithmetic too. Remeasure after a fixture change. In `profile`, reusing the live-token snapshot made MiniSat faster on the five-slot registry (#15995).
- Kani 0.68.0 gets `min_by_key` wrong when the key is a `(bool, u64)` tuple: it reports a smallest element that isn't the smallest, although the same input is right in `cargo test` (#17765). Pick by the flag first, then call `min_by_key` on the number alone. When a counterexample contradicts the code, run that exact state as a unit test before changing either side.
- A new proof in a listed package or included module needs nothing else. For a module in `app` or `ui`, which are too big to build under Kani, include it with `#[path]` from `crates/app/proofs/lib.rs` or `crates/ui/proofs/lib.rs`.
- CI proves on Linux x64 with 16 GB. A proof over about 10 GB needs a smaller fixture. `std::collections::HashMap` with `String` keys is what usually costs most: prove the decision on plain values, or walk every case in `cargo test`.
- Changing a type a proof builds by hand breaks the proof, not the product. Update the fixture in the same pull request.

## PDD Kit

[PDD Kit](https://github.com/githubnext/pdd-kit) installs a pinned Verus, Rust and Lean toolchain per user and checks every proof's trust account. Install it once, then let it pick the backend for a file:

```sh
curl -fsSL https://raw.githubusercontent.com/githubnext/pdd-kit/0.0.15/scripts/install.sh | bash -s -- --version 0.0.15 --minimal
pdd-kit tool verus install
pdd-kit tool backend crates/sync-merge/src/hlc.rs
pdd-kit tool verus knowledge
```

Verus builds the crate and every dependency, so run it on a build machine rather than a laptop someone is using. The trust gate reads the standard library's source to tell which impls rustc trusts, so the toolchain Verus runs on needs `rust-src`. Without it the gate reports every `TRUSTED` line as stray. When Verus runs on your own rustup toolchain, add it with `rustup component add rust-src --toolchain 1.100.0-<host triple>`.

## Verus in a crate

`crates/sync-merge` is the first verified crate: `src/hlc.rs` proves the hybrid logical clock never moves backwards, and stays inside the stamp range it can write. A lemma built on those contracts shows that a tick after observing a peer's stamp sorts after that stamp unless the clock is saturated. `Clock::tick` and `Clock::observe` stay outside `verus!` and only call the proven functions.

| Job | Command, from the crate's folder |
| --- | --- |
| Is the toolchain ready | `pdd-kit tool verus ready` |
| Verify the crate and its SPOTs | `eval "$(pdd-kit tool env)" && "${PATH%%:*}/cargo-verus" verus verify --fwd-verus-args-to roots --tests` |
| Per-function results from a clean build | `pdd-kit tool verus report` |
| Trust account, as CI checks it | `pdd-kit tool verus trust --crate .` |
| Refresh CI's gate after a PDD Kit or Verus bump | `pdd-kit tool verus trust-gate --dir .github/pdd-kit` |

A run counts only when it prints `verification results:: N verified, 0 errors` and `trust` ends with `trust account: justified`.

- Set a crate up with `pdd-kit tool verus scaffold --crate <dir>`. It adds `vstd`, `[package.metadata.verus] verify = true` and `src/verus_specs.rs`. Crates in the root workspace inherit lints, so the Verus cfgs live in `[workspace.lints.rust]` in the root `Cargo.toml`. Then add the crate's folder to the `paths` of `.github/workflows/verify-formal.yml`.
- Prove the real function where it lives: move it into `verus! { … }` with its contract and keep string, I/O and framework code outside, calling it. Never copy code into a separate verified crate.
- Each SPOT is a `#[test]` inside `verus!` under a `/// pdd_spot: <what it pins>` line; Verus proves its `runtime_assert` from the callee's `ensures` and `cargo test` runs it. Give the contract a refuted twin under `#[cfg(pdd_refute = "<name>")]` that Verus must reject.
- Each assumption Verus can't check, such as a hand-written `Clone`, `PartialEq` or `Drop` impl anywhere in a verified crate, carries a `// TRUSTED: <why it is safe>` line directly above it. `TRUSTED` and `pdd_spot` lines are the only comments the no-comments rules accept here, because the trust gate reads them.
- Never leave `assume`, `admit` or `assume_termination`; the gate fails on each.
- A `--cfg` in a workspace's `.cargo/config.toml` rustflags fails the trust gate, because what Verus checks may differ from what ships.
- After bumping PDD Kit, update `PDD_KIT_VERSION` and `VERUS_RUST_TOOLCHAIN` (the Rust release `pdd-kit tool verus knowledge` names) in `.github/workflows/verify-formal.yml`, the `vstd` pin the scaffold writes, and rewrite `.github/pdd-kit/trust-gate.mjs`. That file is generated and stays out of the conventions scan.
