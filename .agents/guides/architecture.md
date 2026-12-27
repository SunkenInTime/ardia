# Architecture and Code Map

Ardia is a desktop and mobile browser aiming for full feature and visual parity with Dia (The Browser Company) with Arc's sidebar layout, built on Chrome's own framework (`Chromium Framework.framework`, Chromium + Helium + Ardia's patch series).

## Stack

- **macOS desktop app (`crates/`)**: Rust + GPUI (Zed's GPUI tracked directly in-tree under `third_party/gpui`). Public Linux and Windows GPUI builds are tracked in #5416.
  - `ardia-app`: `ardia` binary, boot, windows, control socket (`control_protocol.rs`), plugins, sync integration, import, Sparkle updates, WebKit tab coordination and host adapters (`src/webkit`).
  - `ardia-webkit`: native WebKit views, delegates, page scripts, content rules, site data and plugin bridge. Use `cargo test -p ardia-webkit --locked` for the standalone suite. Coordinator and UI integration tests stay in `ardia-app`. WebKit parses a whole content rule list on the main thread of the process that hands it over, so Ardia starts its own binary as `ardia-content-rules` (`content_rules/mac/helper.rs`), which compiles the lists into the shared store, and only looks them up. It compiles in the app only when that helper can't start. On Windows the second engine is Edge's WebView2 (`src/page/windows`), because Google rates it as a verified browser for protected media and rates Ardia's own engine as unverified (#2505). Its pages never attach to the UI: each is a window the app window owns, placed and cut like a Chromium page window. Shared page scripts run there unchanged over a private DevTools channel (`bridge.rs`); a WebView2 controller is never closed inside its own callback (`window::retire`); a page's floating window is Ardia's own (`floating.rs`); WebView2 never tells an app its spelling suggestions, so Windows' spell checker supplies them (`spelling.rs`). A site's JavaScript, image, pop-up, clipboard and autoplay rules apply there too (`rules.rs`; WebView2's own autoplay permission blocks nothing, so the page script does); a site whose cookies are blocked opens in Chromium, because WebView2 can't block cookies. Every hosted page, Chromium's or Edge's, is its own window above the app's, so programs that capture one window would miss it: `crates/ardia-app/src/page_mirror.rs` keeps a DWM thumbnail of each page inside the app window, under the page itself. A page other windows cover completely stops drawing (`crates/ardia-app/src/covered_pages.rs`, #14043): a Chromium page window is sent the `WM_SIZE` a minimised window gets, because that is what Chromium stops for, and an Edge page is told it isn't visible. The page is blank from then on, so its window shows a still picture of it until 100 ms after it draws again. Nothing rests while another program has Windows' capture library loaded (`covered_pages/capturing.rs`) or records from a microphone, since either may be a call, a stream or a recording that shows Ardia, while automation holds a tab or used one in the last 30 seconds, or while a DevTools session is open. The same code tells the app when a window can't be seen, and on Windows the app itself opens and closes the automatic Picture in Picture from that (`media/pop_out.rs`), because the engine there never does. A plugin's program on Windows gets two files in `%LOCALAPPDATA%\Ardia\bin`: `<name>.cmd`, the record of what to run, and `<name>.exe`, a copy of `crates/ardia-app/windows/program_runner.rs` that reads that record. A batch file alone splits arguments at `>`, expands `%NAME%`, and can't be started by Node or found by Git Bash. Ardia adds that folder to the account's PATH once (`plugins/programs/os/search_path.rs`) and notes it in `.on-path`, so it never puts back an entry someone took out.
  - `ardia-sync` runs the desktop sync engine, adapters, vault, Drive transport and durable store. The app supplies `host::MainThread` and the platform `keys::KeyStore`. Run `cargo test -p ardia-sync --locked` for the standalone suite and the `sync_engine::` tests in `ardia-app` for coordinator, key store and cleanup integration.
  - `ardia-fs` provides the shared file and directory handle operations used by sync, plugins and import readers.
  - `ardia-ui`: views, layout, motion, sidebar, command bar.
  - `ardia-state`: persistent store and models.
  - `ardia-theme`: design tokens and layout measurements.
  - `ardia-telemetry`: consent-gated metrics (`usage_counts`, timings, error events).
  - `ardia-profile`: timing probes and profiler helpers.
  - `ardia-shell`: Plugins v3 programmable shell, standalone of `ardia-ui`/`ardia-app`: a QuickJS VM per runtime on its own worker thread (100 ms turn watchdog, heap limit), in-process `oxc` TS/TSX transpile, the interned class-string/fluent style compiler, owned `Snapshot` arenas, the total `Snapshot` -> GPUI materializer (`ShellView`), `HostModule`s, the `NativeWidgetRegistry`, and the `ardia-shell.d.ts` generator.
  - `ardia-engine`: bridge to ArdiaCore (`build.rs` compiles `src/macos/bridge.mm` against `engine/ardiacore/src/ardia/core/public/ArdiaCore.h`; `commands.rs` call table; `events.rs` events; `src/page_script.js` Chromium page script). `--mock-engine` (`ARDIA_MOCK_ENGINE=1`) runs the UI without Chromium.
  - `ardia-engine-ipc`: phase 1 of running Chromium out of process ([`spec/engine/out-of-process-architecture.md`](../../spec/engine/out-of-process-architecture.md)): binary framing, typed commands/events and `SurfaceHandle`s, `EngineEpoch` fencing, the `Supervisor` state machine, the process-group/Job-Object adapter and the non-blocking `EngineClient` (no blocking call exists on it; `engine-ipc-client-blocking` ast-grep rule). `EnginePool` decides which profile has an engine and when it stops ([`spec/engine/engine-pool.md`](../../spec/engine/engine-pool.md)); nothing uses it yet. `ardia-engine`'s `out_of_process` module drives it behind `ARDIA_ENGINE_OUT_OF_PROCESS=1`; the app doesn't start it yet.
- **ArdiaCore (`engine/`)**: Chromium framework with Ardia's native layer linked in. Chromium owns the process (`NSApp` is `BrowserCrApplication`) and the app runs inside its run loop. Passwords, autofill, extensions, zoom, and search engines call Chrome's services directly through `//chrome/browser/ardia` (`engine/chromium`), exported as plain C (`ac_*`); ArdiaCore's window/tab layer is `//ardia/core` (`engine/ardiacore`). Never script `chrome://` pages.
- **Shared cores**: `packages/core` (the bang and TLD lists the Rust omnibox embeds, plus the small TS helpers the site, dashboard and release scripts import), `packages/sync`, and `packages/core-rs` (Rust cores for sync, import, update, migration linked by GPUI and phone).
- **Mobile (`apps/iphone`, `apps/android`, `packages/phone`)**: native SwiftUI iPhone app and native Compose Android app backed by the shared Rust core (`crates/ardia-mobile`). See `apps/iphone/AGENTS.md` and `apps/android/README.md`.
- **Site, docs, dashboard, videos**: `apps/site` (ardia.dev, Astro), `apps/docs` (ardia.dev/docs, Doccupine), `apps/dashboard` (telemetry and triage), `apps/videos` (Remotion), `infra/` (deploy configs), `extras/` (Raycast extension).
- **CLI**: the `ardia` command lives in `ardia-browser/plugins` (`plugins/cli`), pinned in `apps/browser/official-plugins.json` as the Command Line plugin.
- **Patched npm dependencies**: live in `patches/` (`patchedDependencies` in `pnpm-workspace.yaml`). To edit one: `pnpm patch <pkg>@<version> --edit-dir <scratch>`, edit, then `scripts/agent/locked pod -- pnpm patch-commit <scratch>` and inspect the diff (drop bogus `deleted file` entries if pnpm emits them, then reinstall under the same lock).

## ArdiaCore Code Map

Engine files live in `engine/ardiacore/src/ardia/core` (desktop calls through `crates/ardia-engine` and `crates/ardia-app`).

| Concern | Engine | Desktop (GPUI) |
| --- | --- | --- |
| Windows, tab ownership | `ac_browser.h` (`WindowHost` in `ac_window_host*.mm`, `ACWebContentsDelegate` in `ac_web_contents_delegate.mm`, `TabBridge` in `ac_tab_bridge*.mm`), `ac_browser_window*.mm` | `crates/ardia-app/src/coordinator.rs`, `crates/ardia-app/src/tab_lifecycle.rs` |
| Profile lifetime | `ac_window_host.mm` `HoldActiveProfile`: a regular profile's empty Chromium `Browser` closes with its last tab, so each user `WindowHost` holds a `kBrowserWindow` `ScopedProfileKeepAlive` for its active profile, or Chromium's `DestroyProfileOnBrowserClose` unloads the profile and stops its extension service workers; idle unload, profile deletion and engine shutdown release it with `WindowHost::ReleaseProfileKeepAlives` (`engine/patches/build/tests/test_browser_lifetime.py`) | `crates/ardia-app/src/idle_profiles.rs` |
| Tab activation | `ardiacore_window.mm` `-activateTab:`, `ac_window_host_tabs.mm` `ActiveTabChanged` | `crates/ardia-app/src/coordinator.rs`, `crates/ardia-engine/src/commands.rs` |
| Focus guard (hidden instances) | `ac_window_host.mm` (`WindowHost` activation) | `crates/ardia-app/src/cli/mod.rs`, `crates/ardia-app/src/boot.rs` |
| Fullscreen | `ac_browser_window_exclusive_access.mm` (`ExclusiveAccessContext`), `ac_window_host_tabs.mm` `FullscreenChanged` | `crates/ardia-app/src/acted_full_screen.rs`, `crates/ardia-app/src/full_screen_menu_bar/mod.rs` |
| Picture in Picture | `ac_picture_in_picture.mm`; background instances hide in-process PiP windows with `ac_invisible_window.mm`, whose `alphaValue` KVO pin unregisters on `NSWindowWillCloseNotification`; Dia controls in `engine/chromium/.../ardia/pip/`; auto-PiP hook in `engine/ardiacore/apply.sh` | `crates/ardia-app/src/media/pip.rs`, `crates/ardia-app/src/pip_activation.rs`, `crates/ardia-engine/src/macos/pip/ArdiaPiPController.mm` |
| Passwords and autofill | `ac_password_prompts.cc` and `ac_autofill_prompts.cc` in `//chrome/browser/ardia` (every OS), with adapters `ac_password_prompt.mm`, `ac_autofill_prompt.mm` and `ac_desktop_prompts.cc`; `ac_autofill_trigger.mm` | `crates/ardia-app/src/prompts.rs`, `crates/ardia-app/src/webkit/autofill.rs` |
| Screen and tab sharing | `ardiacore_tab_media.mm` (`TabSharingDelegateFor`), `ac_desktop_capture.mm` | `crates/ardia-app/src/screen_share.rs`, `crates/ardia-app/src/screen_share/bar.rs`, `crates/ardia-app/src/screen_share/popups.rs` |
| Restore and discard | `engine/chromium/.../ac_tab_restore.cc`, `ac_tab_restore_history.cc` | `crates/ardia-app/src/tab_lifecycle.rs`, `crates/ardia-app/src/window_frames.rs` |
| Permissions | `ac_permissions.mm` | `crates/ardia-app/src/prompts.rs`, `crates/ardia-app/src/webkit/permissions.rs` |
| Page script | `ac_page_channel.mm`, `ac_page_channel_held.mm`, `renderer/ac_content_renderer_client.cc` | `crates/ardia-app/src/page_script.rs`, `crates/ardia-engine/src/page_script.js` |

### Call Paths and Conventions

- **macOS call path**: `crates/ardia-engine/src/commands.rs` -> `src/macos/bridge.mm` -> `public/ArdiaCore.h` -> `ardiacore_<class>.mm` or `ac_*` export -> `ac_*.mm`; events return via `events.rs`.
- **Linux/Windows engine path**: `crates/ardia-engine/src/desktop.rs` (`linux.rs`, `windows.rs`) -> desktop host routes -> `ac_*` exports (JSON replies).
- **Engine file layout**: one class, category, or concern per file. `ArdiaCore.h` classes live in `ardiacore_{engine,profile,window,tab}.mm` (categories in `ardiacore_tab_<category>.mm`, app delegate hooks in `ardiacore_hooks.mm`). Split files share ivars via one internal header (`ardiacore_*_internal.h` or `ac_<domain>_internal.h` in `ardia::<domain>_internal`).
- **Adding to `ArdiaCore.h`**: one form per call; declare category methods in that category; new exported classes must match `ArdiaCore*` (`ardiacore.exports`). App and engine ship together so call new selectors directly (no `respondsToSelector:`).
- **Adding an `ac_*` engine call**:
  1. Write `AC_PROFILE_CALL(ac_<domain>_<verb>)` (or `AC_ARGS_CALL`) in `engine/chromium/src/chrome/browser/ardia/ac_<domain>.cc` (add new files to `BUILD.gn`; `ac_engine.exports` exports every `ac_*`). Private-window calls carry `offTheRecord: true` and are refused unless marked `ardia::OffTheRecord::kAllow`.
  2. Verify patch series (`scripts/engine/series-zero-fuzz.py --platform all`) and validate on Engine CI (`.agents/guides/engine.md`).
  3. Wire into `crates/ardia-engine` (`commands.rs`, `src/macos/bridge.mm`, `desktop.rs`, `mock.rs`).
- **Page scripts**: macOS Chromium uses `crates/ardia-engine/src/page_script.js`; macOS WebKit uses `crates/ardia-webkit/assets/webkit/*.js`; Linux engine copies `packages/ardiacore/ios/page_script.js` (`engine/ardiacore-linux/copies.tsv`, an engine-key input). When the macOS script starts, Chromium hasn't added the objects only secure pages get yet (`MediaKeySystemAccess`, `Notification`, `ServiceWorkerRegistration`): read them later, like `watchKeys` and `installNotifications` do (#14949). `page_script.test.mjs` fails when the script reads one of its listed objects at the start.
- **WebKit permission questions**: `queried_kind` in `crates/ardia-webkit/src/permissions.rs` answers only camera, microphone and location. Don't add notifications: WebKit passes only the top site, so a frame of another site would read that site's answer (#16871).
- **Removing a WebKit store**: use `page::remove_stores`. Listing or removing `WKWebsiteDataStore`s crashes the app (macOS 15 to 27) when nothing in the process has used WebKit yet, so it makes and drops an empty `WKWebViewConfiguration` first. WebKit refuses while a page or store object is alive, and for about 0.4 s after (#13527).
- **Don't escape `%` in notification text**: macOS and iOS show the body of `UNMutableNotificationContent` as written, so `%%` would show as two signs. Apple's documentation calls it a format string, but tests on iOS 27.2, macOS 26.7 and macOS 15.8 showed otherwise (#17823).
- **Keyboard shortcuts**: macOS menu and defaults live in `crates/ardia-state/src/commands.rs`, `crates/ardia-ui/src/keybindings.rs`, and `crates/ardia-app/src/app_commands.rs`.
- **High-contention shared files**: re-read right before editing and keep edits small and additive in `crates/ardia-app/src/app_commands.rs`, `crates/ardia-app/src/control_protocol.rs`, `crates/ardia-state/src/settings.rs`, `crates/ardia-theme/src/tokens.rs`, `ArdiaCore.h`, `ardiacore_*.mm`, `ac_browser*.mm`.

## Adding a feature once

A feature is written once and works on macOS, Linux and Windows. Only a system call or a file format of the OS may differ.

**Where the code goes**
1. Rules, state, timing and wording go in shared code: `ardia-state`, `ardia-ui`, or a module of `ardia-app` with no OS in it.
2. Something the OS must do or tell us goes in an adapter: one small file per OS with the same functions. It reads or calls, and decides nothing.
3. What an OS offers is a named capability in `crates/ardia-platform` or `crates/ardia-state/src/platform.rs`. Wording per OS is in `platform_copy.rs`, keys are in `shortcuts.rs`. Shared code asks these and never asks which OS it runs on.

**First check that you need an adapter.** Importing the search engine from another browser (#13515) had a macOS file and an empty file for the others. It only read an SQLite file, which works everywhere. The fix is one shared function and no adapter.

**When you do need one**, busy tab warnings (#13514) show the shape. When a tab counts as busy is shared, in `busy_tabs.rs`. Each OS only answers "how much processor time did each page process use?", in `child_cpu/{macos,linux,windows}.rs`: from `libproc` on macOS, `/proc` on Linux and `GetProcessTimes` on Windows.

In `ardia-app`, `src/platform/{macos,linux,windows}.rs` each name their own file:

```rust
#[path = "../child_cpu/linux.rs"]
pub(crate) mod child_cpu;
```

In other crates, choose the file on the module, and name all three:

```rust
#[cfg_attr(target_os = "macos", path = "reading/macos.rs")]
#[cfg_attr(target_os = "linux", path = "reading/linux.rs")]
#[cfg_attr(windows, path = "reading/windows.rs")]
mod reading;
```

A function missing from one file is then a compile error, which is the point. So:
- No shared empty file for "the other systems".
- No default methods or constants in a trait written once per OS.

**When an OS can't do it**
- Set its column in `spec/feature-matrix.json` to `tracked:#N`, or `not-applicable:<reason>` if it never can. Name what is missing under `needs`.
- Don't offer it there, or refuse with a message the person sees. Never return quietly. Commands have a table for this, `crates/ardia-state/src/commands/availability.rs`: Share isn't offered on Linux (#13739).
- If an empty function is really harmless, list it in `spec/desktop-stubs/` with the reason.

**Tests** for the shared rules pass readings in and run on every OS. Each adapter has one small test that makes the real call.

**What fails if you forget**

| You wrote | Check | Fix |
| --- | --- | --- |
| `cfg(unix)`, `cfg!(windows)`, `OsKind::current()`, `.is_mac()` or `PLATFORM` in shared code | `os-split-outside-adapter` in `scripts/lint-patterns.sh` | adapter file or named capability |
| a default in a trait written once per OS | `adapter-trait-default` in the same script | write it for every OS |
| an empty function for Linux or Windows | "Un-baselined non-macOS stub" from `scripts/parity-check.mjs` | implement it, or list it with a reason |
| a matrix row that claims a stub works | "Silent no-op" from the same script | set `tracked:#N` |

Old cases are held in `tools/lint-rules/ratchet/os-split-outside-adapter` (one file per source file; `native`: needs the OS, `history`: could be shared today) and `tools/lint-rules/adapter-traits.json`. Both only shrink.

## Product Design Decisions

- **AI only through the plugin**: the base browser has no AI feature and runs no AI code. AI ships as a first-party Plugins v3 plugin (#2462, #2463), off until enabled, and anything it needs becomes a public extension point. Phone exceptions (Browse for Me and Pinch to Summarize) are documented in the phone docs.
- **AI plugin UX**: reuse T3 Code's chat UX (timeline, streaming markdown, reasoning, work log, composer, copy, tables) with Ardia's Liquid Glass styling — only user messages and the composer use Liquid Glass; AI answers and the timeline run full width with no background; composer tab chips have equal top/left inset; the send button sits concentric inside the capsule end cap.
- **Tab and sidebar UX (overrides legacy/Dia where they differ)**:
  - Long-hovering a dragged tab over another tab opens split view; its first menu option creates a tab group (toggleable in Settings). The hover timer starts immediately on hover and does not reset when the cursor stops.
  - In split view, dragging a tab reorders it or moves it to the other pane.
  - Pressing `Cmd+1`..`Cmd+N` twice on the active tab resets it (keyboard equivalent of double-clicking a pinned/bookmarked tab).
  - Dropping a tab from one group onto a tab in another group creates a nested group.
  - Dropped tabs and groups appear immediately; any post-drop delay is a bug.
  - Horizontal tabs have two modes (`simple` and `genius`) with previews in Settings.
  - The search box animates only on open and close, never while its contents change.
  - Onboarding pages swipe with the same code and feel as the profile switcher.
  - Pinned tabs and bookmarks are distinct concepts; Chrome's bookmarks model is the reference for bookmarks.
- **Motion follows frequency**: high-frequency interactions (tab rows, pinned tiles, folders/groups, toolbar buttons, menus, command bar, tab switches) must be tactile, instant, and snappy with zero bounce, squish, overshoot, or delay. Rare large transitions (sidebar open/close, onboarding, sheets) may use longer curves, soft springs, and glass. When unsure, keep it plain.
- **Site (`apps/site`) Liquid Glass**: replace blurs with WebGL clear Liquid Glass (light borders, consistent across surfaces), never apply glass to cards, keep live refraction updating behind glass at full frame rate without open flashes, and verify on mobile and desktop.
- **Dashboard (`apps/dashboard`)**: use progressive disclosure (overview cards and counts first, details on click, rare controls collapsed) and concise English; keep triage docs updated when pipeline data changes.
- **Licensing**: Ardia's own source files are Apache-2.0 (`LICENSE.Apache-2.0`); distributed builds with the engine are GPL-3.0 (`LICENSE`, `NOTICE`) because the engine carries Helium's patches.
