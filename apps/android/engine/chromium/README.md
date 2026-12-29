# Embedded Chromium preview

Engine Android builds Ardia's Compose app with a bundled Chromium engine. It checks out the
desktop Chromium revision from `engine/patches/build/helium-pins.ini`, applies the five
portable patches selected by `engine/scripts/android/prepare.py` in series order, and stages
Ardia's minimal `//content` embedder (`apps/android/engine/chromium/src`) into `//ardia/android`.
The workflow rejects missing, duplicate, restricted and offset patches. The repository contains
no Chromium binaries.

The embedder replaces Content Shell with a lean production target (`libardia_chromium.so`,
`ardia_chromium.pak`, `ArdiaTabManager`) with no `testonly` targets, no `libtest_trace_processor.so`,
no Content Shell UI or test services, and real Chromium mobile User-Agent and Client Hints via
`embedder_support::GetUserAgent()`. `apps/android/engine/chromium/gn-args.txt` builds with `is_official_build=true`,
`optimize_for_size=true`, `use_thin_lto=true`, `enable_stripping=true`, stripped debug/Blink/V8
symbols and unwind tables, and strips unused Chromium subsystems (Safe Browsing, reporting, PDF,
printing, remoting, extensions, VR/AR/Cardboard/OpenXR, offline pages, spellcheck, Web Speech,
paint preview, Screen AI, TFLite, plugins, desktop CDMs, Cast/media remoting, mDNS, AV1 encoder,
GWP-ASan, Kerberos, WebRTC software H264/tools, V8 debug/disassembler/gdbjit, updater and RLZ).

The build turns the embedder outputs into `ArdiaChromium.aar`. Its manifest includes only the
child process services, without any launcher activity or intent filters. Gradle assigns final
resource IDs, so the packaging step remaps Chromium's resource references to the AAR namespace.
The only launcher is Ardia's. The Rust core, address field, tab strip and settings belong to
the same app as the engine.

Gradle stages the pinned ASM dependency with `:stageChromiumAsm`. The build tests it against
class version 69 before downloading Chromium. The remapper keeps the Chromium, JNI and
protobuf classes while Gradle supplies the app's other dependencies. Chromium references a
fast-out-extra-slow-in interpolator absent from the published AndroidX library, so the preview
uses Android's equivalent path for that reference (#17097).

The preview builds with `-PardiaChromium=<engine directory>` and one matching
`-Pardia.core.abis=<abi>`. The directory contains `ArdiaChromium.aar`, `abi` and `version`.
The app ID is `com.ardia.browser.chromium.preview`. The Gradle selector disables release
variants and refuses upgrade targets. Normal builds use the system provider.

Web tabs (including private tabs via an isolated off-the-record `ArdiaBrowserContext`) each hold a
Chromium `WebContents`. Switching tabs moves the shared rendering surface between them.
`ArdiaBrowserMainParts` and `ArdiaTabManager` pre-warm a spare renderer process via
`SpareRenderProcessHostManager` so new tabs avoid cold-start stalls. `ChromiumPage` observes
Chromium's `GestureListenerManager` with default `RootScrollOffsetUpdateFrequency.NONE` so 120Hz
flings incur zero per-frame compositor-to-UI-thread IPC while still driving instant bottom-bar
collapse/expand and deferring hardware `PixelCopy` snapshots/tone work until flings settle.
Native page zoom (`HostZoomMap`), GPU rasterization, and zero-copy compositing are wired.
Restored WebView state stays on the WebView path. A Chromium page cannot create an unmanaged popup.
Native Chromium data clearing, session serialization, permission and blocking integrations, media
controls, reading and find are incomplete. Use a disposable emulator and test data. Removing the
preview package clears its profile.

The x64 job runs the Ardia instrumentation test on Android 14. It verifies the real Chromium
User-Agent, opens local pages in two real browser tabs, verifies the active WebContents and
history after a switch, reloads and closes both tabs. The arm64 dispatch builds the device APK.
Each job reports the size difference between two single-ABI debug APKs. This excludes any
estimate of Play download size. Neither job publishes a release.

## Comparing both engines on one phone

The arm64 job keeps the two debug APKs, their instrumentation APKs and the engine AAR
as a CI artifact for three days. The WebView control uses `-PardiaEngineComparison=true`
and the package `com.ardia.browser.webview.preview`. Both apps use the same ABI and
native library packaging. Install all four APKs on one dedicated test phone with
fresh preview profiles. Keep brightness, refresh rate, temperature and power state
stable. Use `scripts/dev/agent/locked perflab -- python3 engine/scripts/android/compare.py SERIAL`
with the Android test device serial and adb on PATH.

The test opens the same loopback page with 1,200 articles and scrolls for ten seconds.
After one warmup per engine it runs eight pairs, alternating which engine goes first.
Each sample checks the attached view type and that the document scrolled.
Startup measures process start to a committed activity frame under instrumentation.
Load measures navigation start to the second animation frame after load. The frame
intervals measure JavaScript animation callbacks. PSS covers the browser process
only and excludes separate renderers. The report gives medians and median absolute
deviations. A charge counter delta covers the whole phone and can be missing or
too coarse for this workload. Use a longer controlled power test before drawing
battery conclusions. Debug results describe this workload only.
