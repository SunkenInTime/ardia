# Out-of-process engine: `shell` and `engine` as two processes

Status: RFC, phase 1 landed (`crates/engine-ipc`), phase 2 in progress (the engine serves a shell with
`--ardia-out-of-process-engine`; the shell side is not wired yet). Issue: #12430. Ardia 2.0 points #1, #2, #30, #31.

## Why

Today Chromium owns the process. On every desktop OS the engine starts first and loads the GPUI app into itself
(`ArdiaAppStart`, [api.md](api.md#process-model)); GPUI runs attached to Chromium's UI-thread message pump. Three
consequences follow, and no amount of tuning inside one process removes them:

1. **Boot is gated on Chromium.** The first Ardia pixel waits for Chromium's browser-main startup. The shell cannot
   draw a window, a sidebar or a cached New Tab before the engine is up.
2. **An engine stall is a UI stall.** Any synchronous engine reply, a long task on Chromium's UI thread or a GPU
   process hang freezes the sidebar, the omnibox and every animation, because they share one thread and one loop.
3. **An engine crash is an app crash.** A browser-process `CHECK` takes the whole window down, with every unsaved
   sidebar edit and open popover.

The goal is a Rust-first shell process that is never blocked by, and survives, the Chromium process it drives.

## Goals and non-goals

Goals:

- First shell frame in under 80 ms from exec on macOS, Windows and Linux, before Chromium starts.
- Zero synchronous calls from the UI thread into the engine. The type system makes one impossible to write.
- Zero-copy page pixels: the engine hands the shell an OS compositor surface, never a bitmap.
- An engine hang or crash costs zero 120 Hz UI frames. The shell detects it, tears the engine down with no orphan or
  zombie, and starts a fresh one under a new epoch while the UI keeps drawing.
- Nothing an old engine sends after it was replaced can ever reach the UI.

Non-goals for this RFC: splitting renderers further than Chromium already does, sandbox policy changes, and the
iPhone and Android apps (they already keep UI and WebKit/WebView in their own OS-managed processes).

## Process topology

```
ardia (shell process, Rust, GPUI)                   engine (Chromium browser process, headless)
 ├─ UI thread: GPUI, EngineClient                     ├─ UI thread: Chromium, engine endpoint
 ├─ supervisor thread: Supervisor state machine       ├─ IO thread: frame reader/writer
 ├─ engine writer thread  ── socketpair / pipe ──────▶├─ GPU process, renderers, utilities (Chromium's own)
 └─ engine reader thread  ◀─────────────────────────── └─ compositor exports surfaces (CAContext / DXGI / DMA-BUF)
```

- The **shell** is the process the user launches. It owns windows, input, the sidebar, settings, sync and the profile
  directory lock. It boots GPUI, restores the last window from its own session store and draws it before the engine
  exists; the page area shows the last committed snapshot of each visible tab until the engine's first surface lands.
- The **engine** is Chromium's browser process started headless (no native top-level windows of its own). It owns
  navigation, networking, the renderer and GPU processes, extensions and the page compositor. It never opens a window
  the user sees; every page surface is handed to the shell.
- One engine per profile directory. Multiple windows share it. Each Incognito session gets its own
  engine from `EnginePool` ([engine-pool.md](engine-pool.md)), which nothing uses yet.

### Boot under 80 ms

| Step | Budget | Notes |
|---|---|---|
| exec to `main` | 15 ms | One Rust binary, no Chromium framework load; macOS dyld closure warm. |
| profile lock, settings, session read | 10 ms | Reads only the shell's own files; no Chromium prefs. |
| GPUI window and first frame | 45 ms | Sidebar, toolbar, cached tab snapshots. |
| engine spawn | 0 ms on the critical path | `posix_spawn` / `CreateProcessW` on the supervisor thread, after the first frame is queued. |

The same sequence runs on all three OSes; only the spawn adapter and surface adapter differ.

## Transport

Phase 1 ships the transport in `crates/engine-ipc`:

| OS | Channel | Why |
|---|---|---|
| macOS, Linux | `socketpair(AF_UNIX, SOCK_STREAM)`; the child's end becomes its stdin only, and the engine reads and writes that one socket (`engine_side_channel`). Its stdout and stderr stay free for logs | Private by construction (no path, no listener, nothing another process can connect to). Anything the engine or a library prints to stdout can't corrupt the stream. Later carries file descriptors with `SCM_RIGHTS` for DMA-BUF planes and shared memory. |
| Windows | Two one-way named pipes per launch, `\\.\pipe\ardia-engine-<random>-commands` and `-events` (`process/windows/pipes.rs`); the engine finds the name in `ARDIA_ENGINE_PIPE`. Its stdout stays free for logs | The name is random and refused if it already exists, only the current user can open it, remote clients are rejected, and the shell reads and writes nothing until the connected process is the engine it started. It disconnects anything else that opens a pipe first, and the engine retries a busy pipe for up to 2 seconds. The writer thread starts by flushing, which is what makes the shell accept on the command pipe before it has anything to send. Two pipes, because reads and writes on one synchronous pipe handle wait for each other. |

Handles travel through `process::handles`:

- **macOS, Linux** (`process/unix/handles.rs`): `send_with_handles` and `receive_with_handles` carry one to four file
  descriptors (a DMA-BUF has at most four planes) with `SCM_RIGHTS`, beside at least one byte. The receiver makes room
  for more than the kernel sends at once, so a message with too many is refused and every descriptor in it is closed.
  A plain `read` on the socket silently drops descriptors, so phase 3B reads the channel with `receive_with_handles`.
  macOS has no `MSG_CMSG_CLOEXEC`: a child the shell starts between the receive and the `fcntl` inherits the
  descriptor, so phase 3B must not start processes while it receives there.
- **Which frame a descriptor belongs to** (macOS, Linux, a rule for phase 3B): never the bytes it arrived with. The
  socket is a stream, so one receive can return the end of a frame without descriptors together with the descriptors of
  the next one. Each frame that carries descriptors must state how many, and the sender attaches them in frame order.
  The receiver keeps one first-in, first-out queue per channel, and a complete frame takes its stated number from the
  front. The channel and every queued descriptor are closed when a frame states more than four, when its descriptors
  haven't arrived by its last byte, or when more than four are left once every complete frame has taken its own. The
  limit in `receive_with_handles` is per receive call and doesn't replace this. No frame states a count today.
- **Windows** (`process/windows/handles.rs`): the shell does both directions with `DuplicateHandle`, so the engine
  needs no rights to the shell's process. `take_from_engine` closes the engine's copy and refuses pseudo-handles.

Framing (`frame.rs`) is length-prefixed binary, little-endian:

| Offset | Size | Field |
|---|---|---|
| 0 | 2 | magic `AE` |
| 2 | 1 | version (1) |
| 3 | 1 | kind |
| 4 | 4 | payload length, at most `MAX_PAYLOAD_LEN` (64 KiB) |
| 8 | n | payload |

A decoder refuses a bad magic, an unknown version or an over-cap length from the 8-byte header alone, before it reads
or allocates the payload. The streaming `FrameReader` owns one fixed buffer of `8 + 64 KiB` and never grows it. No
JSON crosses the hot path; payloads are fixed-layout integers and length-prefixed UTF-8 (checked).

Messages (`message.rs`):

| Direction | Message | Payload |
|---|---|---|
| shell → engine | `Heartbeat` | nonce |
| shell → engine | `Command` | seq, then `Navigate { tab, url }`, `Resize { tab, width, height, scale_bits }`, `Close { tab }` |
| shell → engine | `Shutdown` | none |
| engine → shell | every message | the engine's epoch first |
| engine → shell | `Ready`, `HeartbeatAck`, `CommandAck`, `NavigationCommitted`, `Surface` | per kind |

The engine's C++ half of this format is `engine/chromium/src/chrome/browser/ardia/ac_ipc_frame.{h,cc}`, compiled into
the macOS, Linux and Windows engines. `crates/engine-ipc/tests/fixtures/wire-v1.tsv` holds the exact bytes of every
message, plus headers and messages both sides must refuse; `wire_fixture.rs` and `test_ipc_frame.py` each check their
codec against it. A new message adds its row there first.

`ac_ipc_router.{h,cc}` turns those messages into calls on a host. It carries a command out before it acknowledges it, so
nothing the engine sends after a `Close` is acknowledged comes from the closed tab. A command it can read but not carry
out (an address Chromium won't load, a size over 16384 pixels, a scale outside 0.25 to 16) is still acknowledged, and
the host logs it. `Resize` is in pixels, and the page is laid out at that size divided by the scale.

`ac_ipc_host.{h,cc}` is that host, started with `--ardia-out-of-process-engine` from each platform's own entry point after
Chromium's browser has started and instead of loading the app. The shell also passes `--user-data-dir`; on Linux the
engine keeps its own locks in that folder, never in the app's. One frame is read at a time and handled on Chromium's UI thread, heartbeats included, so a hung UI thread stops answering and the
supervisor sees it, and unread commands wait in the socket. On macOS and Linux the engine takes the socket off stdin
in `BasicStartupComplete`, before Chromium starts its first child, and leaves `/dev/null` there: a child that kept the
socket could read other tabs' addresses. The engine's own copy is close-on-exec. On Windows it opens the
shell's two pipes with handles no child inherits, retrying a busy one for up to 2 seconds (`ac_ipc_pipe_win.h`), and
never touches stdin or stdout. A tab exists from its first `Navigate`
or `Resize` until its `Close`. It is a bare hidden `WebContents`: it refuses downloads, new windows and links to other apps, and has none of
Chrome's tab helpers yet, so extensions, passwords and permission prompts don't work in it. An address over the frame cap
is logged and not reported. `Shutdown`, a closed channel, a broken frame, a failed write, a missing epoch or more than
4 MiB of replies the shell hasn't read quits the engine.
`engine/linux/tests/out_of_process_engine.py` drives a built engine through all of this in Engine CI.
`crates/engine-ipc/tests/real_engine.rs` starts a built engine from the real Rust host; Engine CI runs it on Windows
for every branch dispatch, so the two ends of the pipes can't drift apart. `GPUI engine smoke` in `gpui.yml` runs it on
Linux and Windows for pull requests that change either end, against the published engine (on Linux the nearest one), so
it tests the shell's change and not an engine change that isn't published yet. macOS isn't covered: its published engine
is a framework with no app around it to start. On Windows the engine needs `ArdiaApp.dll` beside
it, as every package has: without that file a launch is taken for the WebUI shell before this switch is read. It is never
loaded in this mode, so the test uses an empty one.

Whoever starts this engine can navigate its profile and read every committed address, which can hold a sign-in code. So
macOS and Windows strip the switch on a real profile, as they do `--remote-debugging-pipe`, and the process starts as the
ordinary app; only a scratch or mock-keychain profile serves a shell. Before the shell uses this on real profiles, the
engine must check that the process that started it is Ardia. Linux has no such gate for any switch.

The command set grows by appending kinds. An unknown kind is refused and logged, never guessed at, so an older shell
and a newer engine (or the reverse) fail loudly at the frame, not deep in a handler.

## The zero-sync-RPC UI contract

The UI thread holds an `EngineClient`. Its whole surface is:

```rust
fn submit_command(&mut self, command: Command) -> Result<CommandSeq, BackpressureError>;
fn poll_events(&mut self, out: &mut Vec<Stamped<EngineEvent>>, budget: usize) -> PollSummary;
fn latest_surface_frame(&self, tab: u64) -> Option<SurfaceFrame>;
fn current_epoch(&self) -> EngineEpoch;
```

There is no `send_and_wait`, no future to block on and no lock. `submit_command` is a `try_send` into a bounded
queue; a full queue returns `BackpressureError::Full(command)` at once, with the command handed back, and the UI
decides (coalesce a resize, show a busy state, retry next frame). A command whose encoding can't fit in one frame
returns `BackpressureError::TooLarge(command)` before it is queued, instead of being dropped on the host's thread. One
meant for an engine that was already replaced returns `BackpressureError::EngineReplaced(command)`. `poll_events` drains at most `budget` events with
`try_recv`, lifecycle events (`Started`, `Lost`) first and then engine events. Replies are correlated by `CommandSeq`,
never awaited.

Lifecycle events travel on their own bounded channel, and the supervisor keeps any that don't fit and retries them when
`poll_events` makes room, so a saturated event queue can delay `Started { replacing }` but never drop it. `Overflowed`
counts that wait there add up to one notice, so a burst of drops can't push out a `Lost` or `Started`. The supervisor queues an
epoch's `Started` before it wires that engine's reader. The client also holds back any engine event from an epoch
whose `Started` it hasn't delivered yet, re-checking the lifecycle channel at once. Two independent channels can't
order themselves, so this hold is what guarantees `Started` reaches the UI before that epoch's `Ready` or any other
event. An event whose `Started` never arrives is dropped as stale once a newer engine is announced.

Every command is stamped with the epoch it is meant for: the engine whose `Started` the UI last polled, or the next one
once it has polled that engine's `Lost`. The first engine is meant until then. The supervisor only takes commands off the
queue while an engine is `Starting` or `Running`, and forwards only those stamped with that engine's epoch. So a command
queued for an engine that died never reaches its replacement, and one submitted after the UI saw the loss waits out the
backoff and does. `PollSummary::refused_commands` counts the queued commands refused since the last poll. A backoff long
enough to fill the queue makes `submit_command` return `Full` at once.

Submitting `Close { tab }` fences that tab's surfaces. The client remembers the close's `CommandSeq` and drops any
surface for the tab that is still in flight, until the engine acknowledges that seq or a new epoch begins. A frame the
engine painted before it saw the close can't bring the tab back.

The ast-grep rule `engine-ipc-client-blocking` rejects `recv`, `recv_timeout`, `send`, `lock`, `join`, `wait`,
`read_exact`, `write_all` and `sleep` anywhere in `crates/engine-ipc/src/client*`; `engine-ipc-panic-allowance`
rejects any `allow`/`expect` of `clippy::unwrap_used`, `expect_used` or `panic` in the crate, which denies all three.

Every place that may wait lives on the host's threads. The supervisor never blocks on the command queue; it drains
it with `try_recv` and parks until something is due ([Supervision](#supervision)), and `submit_command` unparks it. That matters because
std's `mpsc` takes the channel's waker mutex on `try_send` whenever a receiver is parked in `recv_timeout`. The writer
blocks on the socket and the reader blocks on the socket. A frozen engine fills the socket,
then the writer's bounded outbox, then the client's bounded queue, and the UI sees `Full`; it never sees a stall.

## Epoch fencing

Every engine process the supervisor starts gets a fresh `EngineEpoch(u64)`: 1 for the first, then strictly
increasing. The shell assigns it (`ARDIA_ENGINE_EPOCH`), the engine stamps every message with it, and the reader
thread drops any frame whose epoch differs from the one its process was started with, then stamps events with the
shell's own value. The supervisor publishes a new epoch (release store) before it spawns that engine.

`EpochFence` on the UI side admits an event only when its epoch is at least the highest epoch it has seen, and ratchets
up when a newer one arrives. `SurfaceSlot` applies the same fence to surfaces and refuses an older frame sequence
within one epoch. So once anything from epoch N+1 (or the published epoch N+1) has been seen, nothing from N or
earlier is delivered or drawn, whatever order the old reader's queued events arrive in. `latest_surface_frame`
returns `None` the moment the epoch advances, so a dead engine's `CAContext` id or DXGI handle is never composited.
`SurfaceSlot` keeps the newest frame of each tab separately (at most `MAX_SURFACE_TABS`, so an engine cannot grow
it without bound), and submitting `Close { tab }` forgets that tab's frame.

## Zero-copy surfaces

`SurfaceHandle` describes a surface the engine's compositor exported; pixels never cross the channel.

| OS | Variant | Engine side | Shell side |
|---|---|---|---|
| macOS | `MacOsCaContext { context_id, width, height, scale_bits }` | `CAContext contextWithCGSConnection:` around the page's root `CALayer` (the same remote-layer path Chromium's GPU process uses for its browser window) | a `CALayerHost` with `contextId` inside the tab's `NSView`, owned by GPUI's native view layer |
| Windows | `WindowsDxgiHandle { shared_handle, adapter_luid, width, height, scale_bits }` | `DCompositionCreateSurfaceHandle`, with the page's swap chain made on it by `CreateSwapChainForCompositionSurfaceHandle`, duplicated into the shell | `IDCompositionDevice::CreateSurfaceFromHandle` as the content of a DirectComposition visual |
| Linux | `LinuxDmaBuf { fourcc, modifier, width, height, stride, offset, scale_bits }`; the fd travels with `SCM_RIGHTS` | Viz exports the page's `GpuMemoryBuffer` as a dmabuf | Wayland: `zwp_linux_dmabuf_v1` buffer on a `wl_subsurface`; X11: `EGL_EXT_image_dma_buf_import` into GPUI's wgpu device |

`scale_bits` is an `f32`'s bits so the descriptor stays `Eq` and byte-exact on the wire. A surface frame carries
`tab`, `frame_seq` and its epoch. The shell keeps showing the last accepted surface until a newer one is accepted, so
a slow engine shows a stale page, never a blank or a torn one.

GPUI shows these surfaces through `ExternalSurfaceView` (`third_party/gpui/gpui/src/window/external_surface.rs`). Each OS
implements `PlatformExternalSurface`: a view of its own that shows one surface, attached through the same native view
hosting that in-process pages use, so placement, stacking and corners have one implementation. `ExternalSurfaceSlot`
drives that host. It repeats the epoch and sequence fence at the compositor, detaches the surface when the epoch
advances, and stays empty for good once closed. A surface the host refuses leaves the one on screen in place.
`every_four_step_sequence_shows_only_the_newest_surface_of_the_newest_generation` walks every four-step sequence of
frames, epoch advances and closes against a reference model. A platform without a host answers with an error (#17722
lists what is left). `crates/app/src/external_surface.rs` turns a fenced `SurfaceFrame` into GPUI's type.

`crates/app/src/page_surfaces.rs` is the shell's half, one `PageSurfaces` per window. After the engine is polled,
the window hands `sync` its pages, each hidden or shown at a size:

- A shown page is sized in device pixels at the window's scale, then its newest surface goes into its slot. A new size
  keeps the old surface up until the engine paints the new one.
- A hidden page keeps its view and surface, so it is on screen again at once. It isn't sized and takes no new surface.
- A page with no current surface (its engine was replaced or stopped, or its tab closed) loses the old one at once, also
  while hidden. `native_view` is then `None`, so the shell can draw its snapshot there.
- A page that leaves the window loses its view. A window reporting `UnsupportedExternalSurface` is asked once per engine.
  A transient creation or presentation failure retries the newest showable frame on the window executor, even if the
  page is idle. The delay doubles from 16 ms to 1024 ms. Hiding the page or retiring the engine cancels the retry.
  The slot rejects sequences below the newest offered, but only a successful presentation suppresses duplicates.
- Only a `CAContext` is shown. A Windows handle or DMA-BUF is refused until it is passed into this process: until then
  its number means nothing here, or names something else.

The app doesn't call `sync` yet, since it doesn't start the engine process.

Two parts of this API are `unsafe`. A host vouches that `native_view` is a live view its platform can attach, in no other
hierarchy, for as long as the host lives. A caller of `present` or `show` keeps the frame's file descriptor or handle open
until the call returns.

On macOS the host is `gpui_macos/src/window/external_surface.rs`: a layer-hosting `NSView` with a flipped page layer, the
same shape as Chromium's own browser window. A new size on the same context id only changes the `CALayerHost`'s bounds
and scale. A new context id adds its layer before the old one leaves, in one transaction.

On Wayland the host is `gpui_linux/src/linux/wayland/external_surface.rs`: a `wl_surface` of its own that the native view
hosting makes a subsurface. It binds `zwp_linux_dmabuf_v1` only when the first surface is made. The format, modifier and
layout are checked first, since the compositor may end the whole connection over a bad one, and the import uses `create`
instead of `create_immed`, so a failed import is an event. The host retains a duplicate descriptor for the newest
pending import and retries a rejection with the same backoff while its serial is current. An import that finishes
after its engine was replaced is destroyed, and a replaced buffer is destroyed once the compositor releases it.

On Windows the host is `gpui_windows/src/external_surface.rs`: a child window with its own DirectComposition device, so it
never touches the renderer's. The handle has to be a composition surface. A shared texture (`CreateSharedHandle` and
`OpenSharedResource1`) can't be a visual's content, so showing one would mean copying it into a swap chain every frame.
The system compositor picks the adapter, so `adapter_luid` is not needed to show it.

## Supervision

`Supervisor` (`supervisor.rs`) is a pure state machine over an injected millisecond clock:

```
Idle ─Start─▶ Starting ─Alive─▶ Running ─Tick(no frame for hang_timeout)─▶ Kill(Hung) ─▶ Restarting ─Tick(backoff)─▶ Starting(epoch+1)
                 │ Tick(startup_timeout) ─▶ Kill(StartupTimeout)   │ Exited ─▶ Kill(Exited)                │ after max_consecutive_restarts ─▶ Failed
any live ─Shutdown─▶ Stopping ─Exited or Tick(grace)─▶ Kill ─▶ Stopped
```

- Liveness is any frame from the current engine; the supervisor sends a `Heartbeat` every `heartbeat_interval_ms` so an
  idle engine still answers. A `SIGSTOP`ped, deadlocked or spinning engine stops answering and is killed after
  `hang_timeout_ms`.
- Liveness is only ever real engine output. Each engine has an intake thread that only reads the socket and never
  waits on the UI, so heartbeat acknowledgements keep a responsive engine alive however far behind the UI is, and a
  frozen engine is still caught while the UI isn't polling. A separate delivery thread moves events from a bounded
  backlog of `backlog_capacity` into the UI queue. It sleeps while the backlog is empty and retries in 1 ms steps
  only while the UI queue is full, so a UI that starts polling drains the backlog at once instead of one event per
  engine heartbeat.
  Events that don't fit in the backlog are dropped and counted, and the supervisor reports the count as
  `Overflowed { dropped }` on the lifecycle channel. The intake then puts one `Resynced { acked, pages }` in the event
  stream before anything else it delivers: the newest acknowledged command and every tab's last committed page. It
  retries on each engine frame, so a heartbeat is enough. An event after a gap never reaches the UI ahead of it. Killing the
  engine's process group ends its intake with EOF. Teardown sets a cancel flag and then wakes the delivery, so delivery
  ends even when the UI never polls again, or when a silent engine survives the kill and keeps its channel open.
- The supervisor doesn't poll. It parks until its next deadline (heartbeat, hang, startup, backoff or shutdown grace) and
  never longer than `heartbeat_interval_ms`, so an idle engine costs about 4 wakes a second. A command, an engine's first frame, a dropped event, an
  engine exit, a shutdown, a dropped client and a `poll_events` that made room for lifecycle events unpark it. Only a
  command waiting for a full writer queue is retried every `poll_interval`.
- Liveness carries the time of the engine's last frame, not of the wake that noticed it, so parking doesn't delay hang
  detection. The time is never more than one heartbeat old: a supervisor that overslept still lets the engine answer.
- Backoff doubles from `backoff_base_ms` up to `backoff_max_ms` (shift capped at 16, saturating multiply). After
  `stable_after_ms` of uninterrupted life the consecutive count resets; after `max_consecutive_restarts` crashes in a
  row the supervisor stops in `Failed` and the UI shows the engine error page instead of a restart storm.
- Epochs never wrap: `EngineEpoch::next` is checked, and exhaustion is `Failed`.
- Every loss is counted in `usage_counts` when sharing is on (`health.rs`, `crates/telemetry/src/engine_process.rs`):
  `engine_process_crashes`, `_hangs`, `_startup_timeouts` or `_spawn_failures` for the cause, and
  `engine_process_restarts` or `_restarts_given_up` for what the supervisor did next. A requested shutdown counts
  nothing. `engine_process_teardown_failures` counts engines whose processes couldn't be confirmed gone. They are counts only, with no URL, title or free text.
- `Stopped` and `Failed` are terminal: no input spawns again.

The OS adapters (`process/unix.rs`, `process/windows.rs`) make teardown total:

| OS | Teardown | Engine exit | Shell death |
|---|---|---|---|
| macOS | the engine is its own process group (`process_group(0)`); `kill(-pgid, SIGKILL)`, `waitpid`, then wait for the group to be empty | `kqueue` with `EVFILT_PROC` and `NOTE_EXIT` | the engine watches its parent pid the same way from a thread of its own (`end_with_the_parent`) and kills its process group |
| Linux | same process group teardown | `pidfd_open` and `poll` | `PR_SET_PDEATHSIG(SIGKILL)`, set in the child before `exec` (`spawn_ending_with_this_process`) |
| Windows | `TerminateJobObject`, then wait for the process and for the job to have no active process | `WaitForSingleObject` on a duplicate of the process handle | the shell holds the only handle to a job with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so its death closes the job and kills the tree |

The exit watch and the parent-death calls live in `platform::process`. One thread per engine waits for that engine's exit and unparks the thread that spawned it, so the supervisor learns of a
crash at once and makes no system call per tick. It doesn't reap: the pid stays reserved until teardown has signalled
the group, so the signal can't reach a process that took the pid over. If the native watch can't be opened (a Linux
kernel before 5.3 has no `pidfd_open`), the thread blocks in `waitid` with `WNOWAIT` instead, which doesn't reap either.

Linux sends the parent-death signal when the *thread* that started the engine ends, not only the process. That is why
the supervisor thread itself calls `EngineProcess::spawn` and outlives every engine it starts; never spawn an engine
from a short-lived thread.

`kill_tree` succeeds only when the engine is reaped and nothing is left of its tree: no process in the group
(`kill(-pgid, 0)` gives `ESRCH`), or no active process in the Windows job. It gives up after 5 s with a `TeardownError`.
The host then starts no replacement until the old tree is gone; each blocked start counts as a failed spawn, so it can
end in `Failed`. `EngineHost::shutdown` returns the outcome as a `Teardown`, also for an engine that failed on its own. A
process that moved itself to another process group isn't seen. On Unix a dead descendant that its new parent never
reaps still counts as running.

`EngineProcess` tears its tree down again in `Drop` if nothing did before. The engine also exits on EOF from the shell's channel, which covers a shell crash while
the engine is still responsive.

## Each tab's last page

`Ledger` (`host/ledger.rs`) keeps the last URL each tab committed, apart from the event stream, so a dropped event or one
the client fences off as stale can't lose it. The intake writes it, even when the backlog is full or already cancelled.
After a loss the supervisor waits up to 250 ms for the dead engine's intake to read what that engine had already sent.
`Started { replacing, pages }` then hands the pages to the UI. They stay in the ledger until the next engine commits its
own, so a replacement that also dies early loses nothing. The ledger takes nothing from an engine that was already
replaced, and only holds tabs the shell opened and hasn't closed, so an engine can't grow it.

Each page carries `acked`, the newest command its engine had acknowledged when the page committed. The shell takes the
page only if its own newest load for that tab is no newer than that. Otherwise the load the user asked for wins.

## Recovery without a dropped frame

The UI never learns about a hang by blocking on it. The sequence on a hang:

1. The engine stops answering. Commands queue until the client's queue is full; `submit_command` returns `Full` in
   microseconds.
2. After `hang_timeout_ms` with no frame, the supervisor thread kills the engine's process group, reaps it, emits
   `Lost { Hung }` and enters `Restarting`.
3. After the backoff it publishes epoch N+1 and spawns a fresh engine. `Started { replacing: Some(Hung), pages }` arrives
   stamped N+1; the client's fence ratchets and drops everything from N still queued.
4. The shell replays the visible tabs' state (URL, size, scroll restore token) as ordinary commands. The page area keeps
   showing the last surface (or the cached snapshot) until the new engine's first surface lands.

The live test `crates/engine-ipc/tests/sigstop_engine_freeze_immunity.rs` proves this on a real child process:
it runs a 120 Hz loop (8.33 ms cadence) that submits two commands and polls events every tick, `SIGSTOP`s the engine
for at least 300 ms, and requires every tick's client calls to finish in under 75 ms. During the freeze, client calls
must take less than a fifth of the freeze in total and each burst less than half that budget. The window ends at
the configured hang timeout (400 ms) or when the UI observes the hang, whichever comes first. Late wake-ups on
CI Macs neither extend the budget nor count as client work (#15505, #19270).

Each frozen tick submits 64 navigations instead of one, more than the queues and socket can hold, so a single tick
is enough to see `Full`. Fewer than 64 may be accepted over the whole freeze. A separate host test blocks a
one-slot writer queue, fills the stalled command slot and the client queue, then drains the writer one frame at
a time. Every accepted navigation must reach the writer in order, even if the live test ran only one frozen tick.
The live test also checks that the frozen process and its group are gone with no zombie, epoch 2 is current with
a fresh pid, and no event arrived out of epoch order.

## Formal verification

Kani harnesses (`crates/engine-ipc/src/proofs.rs`, run with
`RUSTC_WRAPPER='' cargo kani -p engine-ipc --target-dir target/kani-engine-ipc`):

| Harness | Proves |
|---|---|
| `epoch_fence_never_admits_an_epoch_older_than_one_already_seen` | Over any interleaving of observed and delivered epochs, nothing older than the highest seen epoch is admitted and admitted epochs never go backwards. |
| `the_supervisor_stays_bounded_and_monotone_under_any_input` | Over any inputs and clock steps: epochs never decrease, each `Spawn` names a strictly newer epoch, kills and heartbeats name the current one, the restart count stays under its cap and backoff never exceeds its max. |
| `shutdown_from_any_reachable_state_stops_within_the_grace_period_and_never_spawns_again` | From any reachable state, `Shutdown` reaches a terminal state by the grace deadline whatever else arrives, and no `Spawn` follows. |
| `a_resting_supervisor_never_sleeps_past_a_moment_it_has_to_act` | From any reachable state, no tick before the end of the supervisor's rest does anything, and a rest is at least 1 ms and at most one heartbeat. |
| `backoff_never_overflows` | Backoff for any base, max and attempt stays within the max. |
| `the_frame_decoder_never_panics_or_reads_past_its_input` | Any byte slice decodes without panic; a decoded frame lies inside the input and within the cap. |
| `text_decoding_never_panics_or_reads_past_its_input` | Length-prefixed UTF-8 text decodes without panic for any bytes, and the decoded text is never longer than the input after its length prefix. |
| `surface_handle_decoding_never_panics_and_round_trips` | Any bytes decode to a `SurfaceHandle` without panic, and a decoded handle re-encodes to exactly the bytes it was read from. |
| `engine_message_decoding_never_panics`, `shell_message_decoding_never_panics` | Every message kind decodes any payload up to 19 bytes without panic; text and surface fields beyond that are covered by the two harnesses above. |

`SurfaceSlot` is checked by an exhaustive state-space test instead of a Kani harness:
`every_three_step_sequence_keeps_each_tab_on_its_own_newest_current_frame` walks every three-step sequence of offers
(3 epochs, 2 tabs, 3 frame sequences), fence advances and forgets against a reference model in `cargo test`. CBMC's
model of the slot's `Vec` passed 6 GB at two steps, so a bounded harness for it would not finish on a shared Mac.

`resting_until_the_next_deadline_acts_exactly_when_polling_every_millisecond_does` (`supervisor.rs`) runs every pattern
of frames over 12 ms with an exit and a shutdown at any moment (692,224 timelines), and compares each action and its
time with a supervisor that polls every millisecond.

Tab recovery holds a map of strings, so it is walked exhaustively in `cargo test` too:

| Test | Walks |
|---|---|
| `every_five_step_sequence_hands_over_only_the_last_page_of_an_open_tab` (`host/ledger.rs`) | loads, closes, refusals, acknowledgements, commits from two epochs and replacements, against a reference model |
| `every_order_of_commits_and_reads_announces_a_gap_before_anything_after_it` (`host/intake.rs`) | every order of ten commits and reads, with room for one, two or three events |
| `every_six_turn_sequence_ends_on_the_page_the_user_was_last_on` (`engine`'s `pages_tests.rs`) | loads, followed links, engine progress, overflows, crashes and polls, each ending in one more crash |

## Rollout: four strangler-fig PRs

1. **Foundation (this PR).** This RFC; `crates/engine-ipc` with framing, typed messages, `SurfaceHandle`,
   epoch fencing, the supervisor, the OS process adapter, the non-blocking `EngineClient`, a reference engine
   (`ardia-engine-stub`) and the proofs. Nothing in the app depends on it yet.
2. **Headless engine host behind a flag.** An `ArdiaCore` entry point that runs Chromium's browser main without
   top-level windows and speaks the protocol on its stdio channel (`engine/core`, Engine CI). The shell gains
   `ARDIA_ENGINE_OUT_OF_PROCESS=1`, which starts `EngineHost` and routes the existing `crates/engine` command
   table through `EngineClient` for navigation, tab lifecycle and resize. In-process stays the default.

   The shell half is `crates/engine/src/out_of_process.rs`. It assigns the tab ids; a tab's first `Navigate`
   creates its page in the engine. It keeps each open tab's newest URL and size, so a full queue delays a change
   instead of losing it. When a replacement engine starts, it takes the pages handed over and replays every open tab once.
   `poll` runs once per frame.
   A thread made before the engine starts holds `EngineHost` and runs its blocking teardown. A quitting app must join the
   handle `stop` returns, or a hung engine can outlive it on macOS and Linux. The app doesn't start it yet.
3. **Surfaces and OS-native supervision.** `CALayerHost`, DXGI shared handles and dmabuf import in GPUI's native view
   layer; `SCM_RIGHTS` and named-pipe handle passing; `kqueue`, `pidfd` and Job-Object-close exit watching; parent-death
   handling in the engine; consent-gated restart and hang counts in `telemetry`.
4. **Flip and delete.** Out-of-process becomes the default on all three desktop OSes after a nightly cycle with the
   perf gate green; the in-process `ArdiaAppStart` path, `attached_*_application` and the engine-owned message pump
   integration are deleted, with the patches that only served them
   ([headless-patch-retirement.md](headless-patch-retirement.md)).

Each step ships on its own and can be reverted alone.

## Risks

- **Input latency across the process boundary.** Keyboard and pointer events go shell → engine as commands. They are
  small fixed-size frames on a local socket (single-digit microseconds); phase 2 measures end-to-end input-to-paint
  against the in-process build in the perf gate before the flip.
- **Accessibility.** The page's AX tree lives in the engine. macOS uses remote AX elements (`NSAccessibilityRemoteUIElement`)
  keyed by the same token as the `CAContext`; Windows uses UIA fragment roots; Linux AT-SPI's embed socket. Phase 3.
- **IME and drag and drop** cross the boundary as typed commands with the shell as the OS-facing owner.
- **Memory.** One extra process costs the shell's own footprint (no Chromium in it); the engine loses GPUI's.
