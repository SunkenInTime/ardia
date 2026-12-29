# Engine pool: one engine per profile, started on demand

Status: the pool exists in `crates/ardia-engine-ipc/src/pool.rs`; nothing in the app uses it yet. Issue: #17733. Part of
the out-of-process engine ([out-of-process-architecture.md](out-of-process-architecture.md), #12430).

`EngineHost` supervises one engine, and the pool decides how many hosts there are. Today Incognito is an off-the-record
profile inside the regular profile's engine; the pool gives each Incognito session its own.

## Rules

- **Isolation.** Each profile and each Incognito session has its own `EngineHost`, `EngineClient`, threads and process
  tree. A crash or a hang restarts that engine alone.
- **Lazy.** A profile has no engine until `demand` is called for a tab that needs Chromium. Opening a window that shows
  only Settings, WebKit, PDF or blank tabs calls `set_in_use`, which starts nothing.
- **In use means never stopped.** The app marks a profile in use while any window shows it, or while something holds it:
  playing media, picture in picture, DevTools, a CLI hold, a protected tab. `demand` returns `false` for a profile that
  isn't in use. Only closing the pool stops an engine that is in use.
- **Idle.** A profile that has been out of use for `idle_evict_after_ms` is stopped. `None` turns this off.
- **Cap.** When more than `max_live_engines` engines are needed, the pool stops the one that has been out of use longest.
  Engines in use may go over the cap: a window never loses its pages to save memory.
- **Incognito.** Closing the session stops its engine at once. A closed session can't be reopened; the next Incognito
  window gets a new `SessionId`. An open session is never stopped for memory, because its cookies exist nowhere else.
- **One engine per profile folder.** A profile demanded again while its old engine is still stopping, or after that
  engine failed on its own, waits until the old process tree is confirmed gone, then starts. If it can't be confirmed,
  the pool reports `TeardownFailed` and the profile stays closed. The keeper keeps trying while the pool exists, and
  the profile starts once the tree is gone.

These follow what the app does today (`crates/ardia-app/src/idle_profiles.rs`): shown and held profiles stay loaded,
Incognito is not unloaded, and turning Memory Saver off turns unloading off. That code also never unloads the personal
profile, or the only profile. The caller keeps both rules by leaving those profiles in use.

## Identity

`EngineEpoch` counts one host's restarts, so two hosts both start at epoch 1. `EngineLease` names the host: a key plus a
serial the pool never reuses. Every `PoolEvent` carries its lease, so (lease, epoch) is unique in the pool.

## No waiting on the UI thread

`EngineHost::shutdown` joins its supervisor, which may wait `shutdown_grace_ms` for the engine to exit. Each engine
therefore has a keeper thread that owns its host (`pool/keeper.rs`). To stop an engine the pool drops the keeper's
channel. The keeper then shuts the host down, which kills and reaps the process tree, and reports the outcome. `pump`
picks that up without waiting. The `engine-ipc-client-blocking` ast-grep rule covers `pool.rs` and `pool/plan.rs`.

An engine being stopped still uses memory for up to `shutdown_grace_ms`, so for that time there can be more processes
than `max_live_engines`.

**Quitting.** Before the app quits it calls `shutdown` and keeps calling `pump` until one of these is true:

- `is_drained()`: every engine is confirmed gone.
- The app's own deadline has passed. Set it above `shutdown_grace_ms` plus the 5 s a teardown may take.

The deadline is required. An engine that reported `TeardownFailed` keeps `is_drained()` false until its processes are
gone, which may be never. That event alone is no reason to quit, because other engines may still be stopping. At the
deadline the app drops the pool. Each keeper that is retrying then tries one last kill and ends, within about 250 ms.

## Calling it

- Call `pump` on every UI poll. It reports starts, stops, failures and engine events, and starts engines that were
  waiting. Idle profiles are also checked there, so an idle app still needs a slow timer.
- After `Started`, send the profile's tabs to `client(lease)`. It returns `None` when that engine has already been
  replaced; its successor has its own `Started`.
- After `Failed`, show the engine error page. The next `demand` tries again once the failed engine's processes are gone.
- After `TeardownFailed`, tell the person the profile can't reopen yet. `Started` follows if it was demanded and its old
  processes end.
- `now_ms` is any clock that never goes backwards.
- The launch closure runs on the calling thread and must not block. It gives every key its own data folder.

## Proof

`pool/plan.rs` is the whole decision: a pure state machine over a slice of slots. `pool/invariants.rs` states the rules
once for both checkers.

- Kani (`pool/proofs.rs`) starts from any well-formed pool of two profiles and one Incognito session, not only reachable
  ones, and applies any input at any time. Since each step ends well-formed, the rules hold after any number of steps.

| Harness | Proves |
|---|---|
| `any_input_keeps_engines_in_use_alive_and_the_rest_within_the_cap` | No engine in use is stopped, the longest idle goes first, engines are over the cap only when all of them are in use, each lease belongs to one profile, and an input changes only the profile it names before the pool rebalances. |
| `closing_a_private_session_always_stops_its_engine` | From any state, closing a session leaves its engine stopping, and its exit leaves nothing. |
| `a_closed_private_session_never_starts_an_engine_again` | No input revives a closed session. |
| `shutdown_stops_every_engine` | From any state, shutdown stops every engine and the pool drains. |
| `a_closing_pool_never_starts_an_engine_again` | No input starts an engine after shutdown. |

CI runs the crate's proofs in two parts, `engine-ipc-pool` (the four slowest pool proofs) and `engine-ipc` (every other
one), listed in `scripts/ci/kani-suites.json`.

- `cargo test` walks every reachable state of the same pool for each cap from 0 to 3, with and without idle eviction.
- `tests/engine_pool.rs` runs real child processes: a killed engine leaves the others' processes running, closed and
  idle profiles' processes are gone, and a frozen engine doesn't block the caller.
