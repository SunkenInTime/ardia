# Patch retirement for the headless engine

Which of Ardia's Chromium patches go when the engine runs out of process, and which stay. This is step 4, "Flip and
delete", of [out-of-process-architecture.md](out-of-process-architecture.md#rollout-four-strangler-fig-prs).
[patch-lifecycle.json](patch-lifecycle.json) classifies every patch. What each patch does is in [build.md](build.md) and
[build-windows.md](build-windows.md).

## Where we are

On 2026-12-27, on Chromium 159, `engine/patches/series` lists 214 patches and `scripts/windows/engine/series-win` lists 25.
A patch for several OSes counts once under Patches and once for each OS it applies to.

| Class | Patches | macOS | Linux | Windows | Meaning |
|---|---|---|---|---|---|
| `retire-phase-4` | 41 | 13 | 21 | 16 | Only needed while the app and Chromium share a process and windows |
| `retire-now-candidate` | 4 | 1 | 2 | 2 | Looks unnecessary today; #17747 has the evidence and what to check first |
| `upstream-candidate` | 72 | 65 | 51 | 50 | A Chromium (61) or Helium (11) problem; goes when upstream has the fix |
| `permanent-core` | 122 | 74 | 100 | 104 | Ardia's own behavior |

Deleting the 41 removes 3,573 of the 18,541 lines our patches add. Of the 107 Chromium files they change, 98 are then
free of Ardia's changes, 31 of them in `ui/ozone/platform/wayland`. The other nine are also changed by a patch that stays.

`python3 scripts/engine/patch-lifecycle-check.py --report` prints today's counts and every Chromium file each
`retire-phase-4` patch changes.

## What goes at Phase 4

| Group | Patches | macOS | Linux | Windows | Lines added | Main Chromium files |
|---|---|---|---|---|---|---|
| `wayland` | 5 | 0 | 5 | 0 | 1,756 | `ui/ozone/platform/wayland`, `third_party/wayland` |
| `linux-frame` | 6 | 0 | 6 | 0 | 569 | `chrome/browser/ui/views/frame/*linux*`, `ui/gtk`, `ui/base/ime/linux`, `ui/ozone/platform/x11` |
| `appkit-page-view` | 5 | 5 | 0 | 0 | 565 | `content/app_shim_remote_cocoa`, `browser_compositor_view_mac`, `render_widget_host_view_mac` |
| `browser-view` | 15 | 1 | 9 | 14 | 460 | `browser_view.cc`, `browser_widget.cc`, `location_bar`, `omnibox_controller.cc` |
| `appkit-window` | 5 | 5 | 0 | 0 | 126 | `components/remote_cocoa/app_shim` |
| `in-process-app` | 5 | 2 | 1 | 2 | 97 | `chrome_main_delegate.cc`, `startup_browser_creator.cc`, `message_pump_win.cc` |

The `gate` of each entry says what the shell has to do first. A patch goes only when its gate holds on every OS the patch
applies to, so that no feature or fix is lost with it. This plan assumes that the headless engine creates no `BrowserView`.
If it keeps one, the `browser-view` group stays.

Before deleting:

- **Password wiping comes first.** `chromium-linux-ime-password-copies.patch` keeps typed passwords out of memory. The
  shell's input method layer has to do the same before the patch goes.
- **Closed tabs need their own flag.** `chromium-desktop-hosted-closed-tabs.patch` stays, but it reads
  `g_ardia_linux_hosts_normal_windows` and `g_ardia_win_hosts_normal_windows`, which two retiring patches define, and
  `g_ardia_linux_is_companion`, which a third defines.
- **`chromium-cef-carryover-mac.patch` is mixed.** Its key code and resource bundle changes need their own patches first.
- **Some patches that stay look like windowing patches.** Every page is windowless in a headless engine, so
  `chromium-windowless-page-screen-rects.patch` matters more, not less. The Picture in Picture patches stay until the shell
  draws those windows.

Delete in this order, one PR for each group: `in-process-app`, `browser-view`, `linux-frame`, `wayland`, `appkit-window`,
`appkit-page-view`. The first deletion waits until out-of-process is the default on all three OSes and the in-process path
is gone.

## What can go sooner

- #17747 has the four `retire-now-candidate` patches.
- Chromium main already has three of our fixes, so they go at the first upgrade that includes them:
  `chromium-linux-dma-buf-modifier-bits.patch`, `chromium-pip-document-observer-ends-with-its-window.patch` and
  `chromium-mac-soft-navigation-time-origin.patch`.
- [imputnet/helium#3201](https://github.com/imputnet/helium/pull/3201) would replace both `chromium-helium-canvas-noise-*`
  patches. It is still open.

## The check

The Conventions workflow runs `scripts/engine/patch-lifecycle-check.py`. It refuses:

- a patch in either series with no entry in the manifest;
- an entry whose patch is in no series;
- an entry with an unknown class, or with a missing, extra or empty field;
- more `retire-phase-4` patches than the base branch has. Replacing one with another is fine, and each one beyond that
  needs an `override`.

Every entry has `class` and `why`. The other fields depend on the class:

| Class | Fields |
|---|---|
| `retire-phase-4` | `group`, `gate`, and `override` when it adds to the count |
| `retire-now-candidate` | `issue`, such as `#17747` |
| `upstream-candidate` | `upstream`: `chromium` or `helium` |
| `permanent-core` | `area` |

A new windowing patch is work that Phase 4 throws away, so fix the problem in the shell if you can. If only Chromium can fix
it, add `"override": "#<issue>: <reason>"` to the entry. The check can't tell a windowing patch that is filed under another
class, so reviewers have to look at the class of each new entry.
