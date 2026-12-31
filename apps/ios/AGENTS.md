# Native iPhone app

Rules and map for `apps/ios`, `mobile/core` and the `mobile*` crates. The root `AGENTS.md` still
applies (no comments in code, no attribution, issues first).

## What this is

This SwiftUI app is the one `release-mobile.yml` ships, in place of the older Expo app. The native Android app in
`apps/android` shares its Rust core. Use UIKit for features such as WKWebView hosting that need it.

Logic shared with the Mac lives in Rust and reaches Swift through UniFFI. UniFFI is pinned to `=0.33.0` and uses proc
macros. The app links a single Rust static library: `mobile`, which also re-exports the `engine-ffi` and `import-ffi` C
functions. Toolchain: Swift 6 language mode, strict concurrency complete, MainActor default isolation, warnings as
errors, iOS 26 minimum, iPhone only.

## Layout

`apps/ios`
- `Ardia.xcodeproj` is generated. Run `node apps/ios/scripts/generate-project.mjs` and never edit
  `project.pbxproj` by hand. Targets: `Ardia`, `ArdiaShare`, `ArdiaOpen` (the Action extension) and `ArdiaWidgets`. They use
  file-system synchronized groups, so adding a source file needs no regeneration. Ids are content hashes, so the
  output is stable. `generate-project.mjs --check` writes nothing and fails when the checked-in project, schemes or
  test plan differ from the generator, or when its `IDENTITIES` table differs from `AppIdentity.swift`.
- `App/`: the app target. `ArdiaApp.swift` reads launch options and builds the model. `CoreBootstrap.swift` opens the
  core. `BuildFlags.swift` reads `ArdiaTestBuild` and `ArdiaDefaultBrowser` from Info.plist. App Intents and
  Shortcuts are here too.
- `Config/`: Info.plists and entitlements per target. `Ardia-DefaultBrowser.entitlements` adds
  `com.apple.developer.web-browser` when `ARDIA_DEFAULT_BROWSER=YES`. Bundle ids, the app group, the URL scheme,
  display names, background task ids and quick action types all come from `ARDIA_IDENTITY` (see App identity).
- `Extensions/Share`, `Extensions/Action`, `Extensions/Widgets`: each extension writes to the App Group outbox
  (`CoreOutboxWriter.swift`) and checks links with `CoreLinkGate.swift`. None of them opens the database.
- `ArdiaUI/`: a local Swift package with one module per feature. It builds for iOS and macOS, so most tests run with
  `swift test`.
  - `ArdiaDesign`: tokens, glass, motion, haptics, components, the cross-module contracts in `Contracts/` and
    `Identity/AppIdentity.swift`. It follows the desktop design system from #9328: 12 `SemanticColor` roles with
    `SemanticPair` contrast floors, five `CornerTier`s, a `TextRole` scale (`.textRole(_:)`), `ArdiaButtonStyle`
    kinds and a shared `.loading(_:)` busy state. `DesignTokenGuardTests` rejects raw colors and token radii outside
    `ArdiaDesign`, and ratchets raw `.system(size:)` fonts and hand-built controls (`onTapGesture`, plain button
    styles) against a per-file baseline that may only shrink.
    An alert or a confirmation dialog goes in `.asks { $0.alert(…) }`. It hangs the dialog on a clear view without the
    Space's tint, which iOS would use for the buttons' text (1.0 to 1 in dark mode over a light page, #17731).
  - `ArdiaShell`: `AppModel`, routes, the root view, toasts, link intake and the `CoreServices` protocol.
  - `ArdiaSystem`: App Group paths, outbox, share sheet views, widgets data, Spotlight, quick actions and debug screens.
  - `ArdiaIntegration`: the intent router, app link signer, Spotlight tab indexer and quick actions wiring.
  - `ArdiaWeb`: `WebTab` (one WKWebView per tab), navigation policy, page scripts, downloads, passwords, reader,
    summaries and tab snapshot storage. `Overlays/` holds the page views every browsing surface shows: the failure
    view, the request alerts, the password save banner and fill pill, and the summary stage.
  - `ArdiaBrowsing`: the browsing screen, its bar, gestures, overlays and reader root.
  - `ArdiaDuo`: the iPhone Duo surfaces. The wide and half-folded layouts (page card, toolbar, sidebar and its
    panel) and the open Duo's tab rail in the status strip. `ScreenSpace`, `ScreenLayout`, `DuoCanvas`, the hinge,
    division and occlusion probes and `DuoMetrics` live in `ArdiaDesign/Screen` because search and the app read them too.
    The occlusion probe ignores the safe area on purpose: inside it, an open Duo reports no status area (#14743).
    `BarStrip` lives there too: on the closed Duo the page, start and deck bars put their side buttons in the status
    strip, and only the deck goes back to one row while its keyboard is up, so no button rides up under the clock (#14744).
  - `ArdiaSearch`: the search stage, field, rows and voice.
  - `ArdiaStart`, `ArdiaDeck`, `ArdiaLibrary`, `ArdiaPageMenu`, `ArdiaSettings`, `ArdiaOnboarding`: one screen each.
  - Feature modules depend only on `ArdiaDesign` and `ArdiaShell`. Only three more edges exist: `ArdiaBrowsing` and
    `ArdiaDuo` to `ArdiaWeb`, and `ArdiaWeb` to `ArdiaSystem`. `ArdiaSystem` depends on `ArdiaDesign` for `AppIdentity`. Anything
    else goes through a contract.
- `ArdiaRuntime/`: an iOS-only package that implements the `ArdiaUI` protocols on top of the Rust core
  (`Live*Source`, `LiveServices`, `CoreRuntime`, `SyncCoordinator`, `KeychainItem`, `CorePaths`, the legacy import
  and pairing migration). It is the only Swift package that imports `ArdiaCoreKit`.
- `Ardia.xctestplan`: the app's test plan (ArdiaUI test targets, random order).

Rust and packaging
- `mobile/core`: the Swift package `ArdiaMobileCore`. It contains `ArdiaMobileFFI.xcframework` (built, not
  committed), `Sources/ArdiaMobile/ArdiaMobile.swift` (generated, not committed) and the hand-written `ArdiaCoreKit`
  (`CoreClient`, `CoreEvents`, typed `throws(CoreError)`, cancellation). See its `README.md`.
- `crates/mobile`: the UniFFI facade (core, worker thread, events, library, omnibox, sync, content rules, logging).
- `crates/mobile-store`: the SQLite store (schema, migrations, tabs, history, bookmarks, downloads, outbox and the
  Expo import in `legacy.rs`).
- `crates/mobile-sync`: the phone's sync engine, a port of the TypeScript companion, checked against the
  vectors from `crates/mobile-sync/tests/vectors`.
- `crates/sync-merge`: the HLC and merge, shared with the Mac. `state` re-exports it.
- `crates/omnibox`: omnibox ranking and the single URL and input safety gate. `state` re-exports it.
- `crates/content-rules`: compiles filter lists into WKContentRuleList chunks.
- `crates/uniffi-bindgen`: the bindgen binary, built from the same pinned UniFFI.
- `scripts/mobile/build-core.sh`: builds the xcframework (`aarch64-apple-ios` and `aarch64-apple-ios-sim`, cargo
  profile `mobile`) and generates the Swift. It hashes its inputs and skips the build when nothing changed.
  `--force` rebuilds, `--device-only` skips the simulator slice, and `--check` builds nothing and fails when the
  framework is stale.
- `.github/workflows/ci.yml`: fmt, clippy and tests on Linux in `checks`, and a checksum-pinned cargo-deny in `deny`
  when a manifest, the workspace lockfile, the Rust toolchain, Cargo configuration or the check itself changes.
  `.github/workflows/maintenance.yml` also checks workspace advisories daily.
- `.github/workflows/_mobile.yml`: the xcframework build and the `ArdiaMobileCore` simulator tests on macOS.

## Build and test

Run these from the repo root. Keep `CARGO_TARGET_DIR`, `TMPDIR` and `-derivedDataPath` somewhere you own.

```sh
scripts/mobile/build-core.sh
xcodebuild build -project apps/ios/Ardia.xcodeproj -scheme Ardia \
  -destination 'generic/platform=iOS Simulator' ARCHS=arm64 -derivedDataPath <dd>
cd apps/ios/ArdiaUI && swift test
cd apps/ios/ArdiaRuntime && xcodebuild test -scheme ArdiaRuntime -destination 'platform=iOS Simulator,name=<iPhone>'
cd mobile/core && xcodebuild test -scheme ArdiaMobileCore -destination 'platform=iOS Simulator,name=<iPhone>'
cargo test -p mobile -p mobile-store -p mobile-sync -p omnibox -p sync-merge -p content-rules
node tools/checks/conventions/conventions.test.mjs
```

- The `Ardia` target's first build phase, "Check Mobile Core", runs `build-core.sh --check`. A missing or stale
  xcframework fails the build with a message to run `build-core.sh`. On a machine without `rustc` it only warns.
- Only arm64 slices are built. Intel simulators and `x86_64` are not supported, so always pass `ARCHS=arm64`.
- `swift test` covers the `ArdiaUI` modules that build on macOS. Some views compile only for iOS (`#if os(iOS)`).
- Tests keep their store in memory with `ScratchDefaults` (`ArdiaTestSupport`), because every `UserDefaults(suiteName:)` name leaves a plist in
  the Mac's `~/Library/Preferences`.
- `ArdiaRuntime` and `ArdiaCoreKit` link the static library, so their tests run only on an iOS simulator.
- Both phone apps sync through `crates/mobile-sync`. Keep the format vectors in `crates/mobile-sync/tests/vectors` and the cases in `crates/mobile-sync/tests/integration/scenarios.rs` in sync when the format changes.

## Decisions

Storage
- The database is `Application Support/Core`, file protection `completeUntilFirstUserAuthentication`, and included in
  backups. `Application Support/Sync` uses the same protection and is excluded from backups. `CorePaths.prepare` sets
  both.
- Tab snapshots and other caches live in `Caches`. Private tabs and history are never written to disk.
  `Documents` holds only Downloads. Incognito downloads go to `tmp/PrivateDownloads/<session>`, out of Files, and are
  deleted when the private session ends and at the next launch.
- Clear Data on Exit (`ClearOnLeaving`) runs when the scene enters the background, never on `inactive` (Control Center,
  the app switcher). It removes open, archived and Incognito tabs in every space, their groups, saved page state and
  pictures, history, all website data, cached icons, Night Shade's list of dark sites, and the tabs in widgets, Spotlight
  and Siri. It keeps bookmarks, the Reading List, downloads, passwords, per-site choices and settings. Clearing history,
  here or by hand, blanks the addresses of the downloads it covers, and a blanked address stays blank when that
  download ends (#15935). The rules and the `privacy.clearDataOnExitPending` mark live in the Rust core
  (`browsing/src/exit_clear.rs`, `ClearOnExit`):
  the mark is set while Ardia is in use and goes only when every part succeeded with no return in between. A launch that
  finds it clears in `CoreRuntime.open` before the core is installed, so no tab can show, for at most 15 seconds.
  Coming back stops a clear that is still running, so it never deletes what the new visit opens, and the next exit
  finishes it. A video in Picture in Picture holds the clear off until the next exit or launch. A new store of tab or
  history data must be added to `LiveServices.forgetStoredBrowsing`.
- Talk to Me's old `UserDefaults` copy stays until a later launch finds the Rust value saved, and follows changes until
  then, because store writes are queued and one can be lost (#14812).
- A synced iPhone copies the Mac's search engine once (`crates/mobile/src/mac_engine.rs`), then keeps its own, so a later
  change on the Mac does nothing on purpose (#14099). `search.engineSettled` marks the copy, or an engine picked on the
  phone, as final. Android never copies.
- Keychain items are `ThisDeviceOnly`, not synchronizable, and use the data-protection keychain. `KeychainItem.write`
  updates in place and falls back to add.
- At launch, only a missing sync key (`KeychainProblem.missing`) asks people to connect sync again. Any other Keychain error
  keeps the pairing, shows sync as waiting and is tried again. A `pairing.json` that is there but can't be read is tried
  again too, with Connect still on screen in case it never can be. The same goes for the old Expo `sync.json`,
  `sync.expo-handled` and `retire.json`, but a pairing that works is kept as it is and they are read again at the next
  launch. When `sync.json` shows the old pairing is lost, an unreadable `retire.json` doesn't hold that up: it is left as
  it is, and the next launch adds the old device ids. Connecting sync again before that passes them to the new pairing, and
  deletes `retire.json` only if it could be read. The ids in a `retire.json` that was kept wait for the next connect,
  because the Rust core takes old device ids only when a new pairing first starts.
  If no pairing can be loaded at connect time, sync fills any remaining retirement slots after stopped devices
  with ids from the Keychain. It reads them before saving the new key, ahead of Expo key cleanup (#15794).
- A launch deletes Expo's sync keys only once `sync.json` is gone or was dealt with. Until then the phrase isn't moved
  behind Face ID. Connecting deletes matching Expo keys after the new pairing is saved and sealed. Turning sync off
  records the cleanup with the pending stop. If Expo holds the only key, Ardia saves and checks native sync material
  before deleting matching keys. A failed cleanup retries before Expo import, retirement or a new connection (#16081).
  Finishing an older turn-off at launch still deletes that device's Expo key without checking (#16080).
- While `stopping.json` (stopped devices still to retire) is there but can't be read, new entries go to `stopping-2.json`. The
  unread file is never written, moved or deleted, and the next save joins both once they can be read.
  A changed Expo `sync.json` saves the previous device and its ghosts here before replacing it. An update of the same
  device keeps the ghosts in the pairing itself. A stop saves them with the pending stop, ahead of any older stop
  (#15930). A loss saves them before dropping the pairing. If a required write fails, the pairing stays on disk
  and sync waits to retry without starting a session or moving the Expo key. Settings keeps Stop Syncing available
  for that saved pairing without offering to reconnect its folder.
- Lists of old sync devices are newest first and `SyncStopping.unique` keeps the first 16, so the oldest are forgotten.
  Only `retire.json` is oldest first on disk, as released builds write it.
- Password filling follows the same rule (`EnclavePresenceKeys.problem`): only a key or sealed phrase that can never work
  again is `keyLost`, which tells people to connect again. An unknown error is `failed`, so the next fill tries again.
- A locked store waits for protected data. A damaged store is set aside once (`CoreClient.setAsideAndReopen`) and
  reopened; a second failure shows a message. A store written by a newer Ardia fails with its own message.

App identity
- `ARDIA_IDENTITY` picks one of three identities. Every target's bundle id, the app group in all five entitlements,
  the URL scheme, display names, `BGTaskSchedulerPermittedIdentifiers` and the static quick actions derive from it.
  Info.plists carry `ArdiaIdentity`, and `AppIdentity.current` maps that name to the same values at run time
  (app group, scheme, keychain services, background task ids, control kinds, quick action types, Darwin
  notifications, log subsystems). A missing or unknown name means `isolated`.

  | `ARDIA_IDENTITY` | Bundle root | App group | Scheme | Name |
  | --- | --- | --- | --- | --- |
  | `isolated` (default) | `com.shivamhwp.ardiarust` | `group.com.shivamhwp.ardiarust` | `ardiarust` | Ardia Rust |
  | `replacement` | `com.ardia.browser.ios` | `group.com.ardia.browser.ios` | `ardia` | Ardia |
  | `fixture` | `com.shivamhwp.ardiaupgrade` | `group.com.shivamhwp.ardiaupgrade` | `ardiaupgrade` | Ardia Upgrade |

- Isolated is the default for Xcode, CI and every command in this file. It installs beside Expo and cannot see the
  Expo container.
- Replacement is opt-in only: pass `ARDIA_IDENTITY=replacement` to `xcodebuild`. It matches the shipping Expo app
  the shipping identity: bundle ids `com.ardia.browser.ios` plus `.share`, `.open` and `.widgets`, products `Ardia.app`,
  `ArdiaShare.appex`, `ArdiaOpen.appex` and `ArdiaWidgets.appex`, team `U5L5T3NGVV`, app group
  `group.com.ardia.browser.ios`, `ardia://` links, the `com.ardia.browser.ios.sync` task and the
  `com.ardia.browser.ios.{in-app-logins,chatgpt,control.*}` names. Installing it over Expo keeps Expo's data
  container, app group and keychain, so the legacy import and pairing migration run for real. Never install it
  on a phone that holds someone's real Expo data until rollback is proven.
- Fixture uses its own ids and Expo's file layout. `scripts/seed-upgrade-fixture.sh seed` installs a fixture build on
  a booted simulator without launching it and copies an Expo-shaped tree into its data and app group containers.
  Launching it exercises the import in a fresh app container. `verify` then proves the Expo files kept their bytes, inode and mtime.
  Keychain items cannot be seeded, so the fixture covers the missing-key paths only.
- The app target's first build phase, "Check App Identity", fails unless the bundle id, app group and scheme match
  the chosen identity, and warns on every replacement build.
- The Expo database is never written. The import copies `Application Support/SQLite/browser.db` and its `-wal` and
  `-journal` into staging, reads the copy in bounded batches that resume after a kill, and records a baseline. If Expo runs
  again, the importer looks for new tabs and visits and carries changed settings over only when the native
  value still matches the original. It does not mirror Expo deletions or send native changes back. Proof:
  `crates/mobile-store/src/legacy.rs` tests and `ArdiaRuntimeTests/LegacyImportTests.swift` hold a live WAL
  connection open, import twice, reset a damaged native store, and compare bytes, inode, mtime and the folder listing.
- The Expo pairing in `Sync/sync.json` is only read (`LegacySyncPairing.swift`). The device id, folder bookmark,
  subfolder and `chainSeen` carry over, and the existing sync key is reused until the next sync start seals it behind
  Face ID and deletes Expo's readable copy, so a reinstalled Expo build has to pair again. The SHA-256 of the handled bytes goes to
  `sync.expo-handled`, so the same file is never carried over twice. If the key or folder is gone, the old device id
  goes on a retire list and Settings asks the user to connect again. A working pairing marks the loss recovered in
  `retire.json` so a later stop stays off. The ids stay there until the next connect, even if the pairing is replaced
  (#15838). A new loss resets the flag. Connecting before the file was dealt with, or while
  `sync.expo-handled` can't be read, gives its device ids to the new pairing to retire and marks it handled. If
  `sync.json` can't be read then, the next launch that can read it adds any missing ids to the pairing for the
  next connect. If the file is the one the pairing has seen but isn't marked handled, each launch and turning sync off
  save its ids in the pairing first and then mark it. `LegacySyncPairingTests` proves `sync.json`
  keeps its bytes, inode and mtime through every outcome.
- Saved passwords use their own Keychain accounts (`native-state`, `native-key`). The Expo `state` item is read only
  until the native app first writes its own, and nothing writes or deletes the Expo accounts.
- Reinstalling the Expo build has to bring the user's data back, except the sync pairing (see above). Keep that true.

Sync
- The wire format matches the Mac exactly, including the iPhone's `pws:` writes. `mobile-sync` tests run every
  vector in both directions against the Mac's Rust engine and the TypeScript folder.
- The clock lead rule is shared by Rust (`sync-merge/src/hlc.rs`, `scope.rs`) and TypeScript
  (`crates/sync-merge/src/hlc.rs`, `scope.ts`). A stamp more than `MOST_CLOCK_LEAD` (30 days) ahead of the local clock
  stays unapplied. The file becomes eligible for retry when the stamp enters range or the replica reloads.
  Malformed stamps wait until reload. The clock ignores both, and compaction drops tombstones stamped beyond
  the lead. Change both sides together.
- A session keeps the folder it opened. When a cycle can't list it, `SyncCoordinator.reopenFolder` resolves the saved
  bookmark again and starts a new session only if that folder has the sync data. It never uses `change_folder`, which
  is for a different folder and resets what the phone knows about it (#15347).
- A chosen folder without sync data is searched for a sync folder inside it (`SyncCoordinator.find`). One from another
  recovery phrase is reported on purpose, not skipped for an empty folder, which would connect to nothing (#18843).
  If `Ardia Sync` is unreadable, stop the search even when `Netnyahoo Sync` matches. A readable, empty
  `Ardia Sync` still allows the matching older folder (#19413).
- `movePairing` puts back the `chainSeen` from before the folder check on purpose: a sync that ends during the check
  saw the old folder, not the new one (#15734).
- Spaces belong to the Mac and are read-only on the phone. The phone clears a deleted Space only when
  the conditions in [Deleted Spaces](../../crates/sync/README.md#deleted-spaces) hold. Bookmarks are add-only.
  The phone queues a SaveBookmark outbox item and never edits, moves or deletes.
- Not in this pass: Google Drive transport and compaction on the phone.

UI
- WKWebView, one per tab, hosted through UIKit in `ArdiaWeb/Host`. Unloaded tabs keep their interaction state and a
  snapshot.
- `WKWebView.stopLoading()` before `didStartProvisionalNavigation` is lost, and the load then never ends. `WebTab`
  shows the load as stopped at once, and `LoadStart` holds that Stop and sends it when the load starts. It keeps every
  load `WebTab` asked for until that load or a newer one starts, because a Back or Forward within the page never starts
  and WebKit doesn't say so in advance. A newer load replaces a held Stop: a new address at once, Back, Forward and the
  page's own loads once WebKit asks the policy about them. WebKit asks in order, and a page's load has no `WKNavigation`
  before it starts, so an ask that fits no waiting request is the page's. `LoadStartTests` tries every order of events.
  Don't end the wait on `isLoading` or the address: both can change while the load still waits. Pass every load `WebTab`
  starts through `requested(_:)`, except the one `repairHistory` asks for and refuses. The site can still get the
  request (#15686).
- WebKit can lose the page it kept for Back or Forward, through low memory or cleared website data, and then never shows
  it (#17340). `LostStepWatch` goes to the same entry once more when an allowed step hasn't started after 3 seconds, or
  its data arrived and it isn't shown a second later. A step within the page never starts either: its new address ends
  the watch. A swipe or the page's own Back doesn't name its entry, so a second try needs an address that is in the
  history once. A lost page always has `isLoading` true.
- After a Stop during a redirect to another site, WebKit can drop the load without a callback and keep `isLoading` and
  `url` on it. `StoppedLoad` ends it on our side; read `WebTab.pageURL`, not `webView.url`, for the page on screen. The
  dropped load is also in WebKit's saved state, so the tab keeps its last save while that still holds the page on screen.
  If the page moved since then, the tab marks the new save and refuses the dropped request on restore. Once WebKit
  finishes cancelling it, reading and reapplying `interactionState` opens the current item with both lists intact.
  Going straight to the already-current item did not reopen the page (#15725, #16237, #16075).
- After Back to a page that now needs its own process (COOP), WebKit commits it but keeps `isLoading` and the old `url`,
  and its history entry stays old too. `StoppedLoad` ends that load when the page finishes, and `pageURL` reads WebKit's
  `_committedURL` (SPI) from the commit on (#15758). The history entry can still point at the old page, so only a
  stopped redirect gets the current-item marker on save (#16075).
- After Stop ends a Back or Forward to another site, WebKit's history stays on the page never reached. `WebTab` asks for
  that page again and refuses it, which puts history back without a reload; until then it shows the page's own address
  and holds the next Back, Forward, Reload or typed address (#15800).
- WebKit can lose a Back or Forward that asks the server and is now redirected to another site: the address returns to
  the history page's and the load never ends. `HistoryStep` spots that and `WebTab` opens the redirect itself, once. A
  healthy load can show the same sign, so it counts only when the page on screen is from the history page's site, the
  redirect isn't, and the page answers a script before WebKit asks for another request. The policy callback in `WebTab`
  isn't `async` for that reason: an async one ran after the answer. The redirect opens with `WKWebView.load`, which drops
  Forward. `location.replace` from the page on screen would keep it, but shows that page the redirect's address, lets it
  cancel the load and can open another app. After Stop the redirect is still reopened, and stopped as it starts, because
  `stopLoading()` leaves WebKit loading on the history page. `HistoryStep` keeps that Stop: a link that starts first would
  use up the one in `LoadStart`. A redirect that isn't a GET is never asked for again, so its load only ends in Ardia (#15546).
- On every screen, `PageSideInsets` keeps the web view's scroll view on `.always` so UIKit folds both side safe
  areas (#4640) and software keyboard overlap into `adjustedContentInset` alongside `obscuredContentInsets`.
  `contentInset.top` subtracts `safeAreaInsets.top` from the wanted top clearance so the top clears the status bar
  or Duo toolbar exactly once. `obscuredContentInsets` doesn't extend how far a page scrolls, so
  `contentInset.bottom` adds the open bar's room (`endRoom`) less what UIKit already adds for the home indicator or
  the keyboard. `endRoom` stays the same when the bar folds: the bar opens at the end of a page, and an end that
  moved with it could fold it again.
  The exception is a page moving to or from Tabs, or during a bar swipe (`heldInsets`): its safe area shrinks as its
  top moves down the screen, and following it scrolls the page, so the insets stay fixed on `.never` until the page is
  at rest (#13310, #14014). In landscape nothing is held: there is no top band to lose, and the sides need `.always`.
- Back or Forward while another page hasn't shown yet loses the tab's history in WebKit: the page moves and its list
  doesn't. So `goBack()` and `goForward()` in `WebTab` stop that page first, and only then: stopping a page that has
  shown would cut off what it still loads. `hasAllowedPage` is there because `isLoading` is false while a link to another
  site waits to start. A stop during a redirect to another site goes through `StoppedLoad` too, or a step within the
  page would show that site's address and load for good. WebKit asks the navigation delegate `shouldGoTo` before it
  moves the history cursor, including for a completed swipe within a page. It asks for a page's own `history.back()`
  too, which must not stop what the person just opened, so `PastHistorySwipe` watches WebKit's edge recognizers and
  `lastSwipe` marks the step that follows within a second. A cancelled swipe sets it too. Only stop a previously
  allowed or provisional page there, outside history repair. The step itself can already look like a new load (#15927,
  #16075). WebKit can still ignore a stop in the few milliseconds around its policy answer or a redirect (#16068,
  #16221).
- Stack puts the tab you used last on top, and bar swipes follow the same order, ignoring tab groups (`stack_order` in
  the shared core). `DeckModel` reads that order each time Tabs opens and keeps it until the next time, so picking a tab
  never reshuffles the cards on screen (#12910). Closing the current tab there makes the card under it current. Grid,
  keyboard tab switching and the Duo sidebar use the fixed tab order (#13307).
- With no tabs left, Start is the home screen: closing the last tab, by any route, leaves Tabs for it, and a relaunch
  doesn't reopen an empty Tabs. Start opens search by itself only when Ardia starts with no tabs, so closing the last
  one shows the icon and not the keyboard (#3235).
- The front card of a stack sits right of the centre on purpose, to leave room for the pile on its left. A card on its
  own is centred over the bar. Place the current deck's cards with `DeckModel.placed(_:)`, which glides between the two.
  A preview of another space goes by its own card count, and a card or page on its way out keeps the value it left with.
  On the closed Duo the card stays put while the keyboard moves the bar, so tapping the field never shifts it (#16106).
- The search morph is one progress value (`MorphingField`, `SearchMorph`): the field frame, the anchor glyph and
  tint, the text and the sheet are all functions of it, so a fold retraces the open on the same curves.
  `MorphMachine` (opening, open, closing, departing, gone) carries a generation so a stale completion never hands
  the field back after a reopen. The open starts on `keyboardWillShow` with a 300 ms fallback. Asking for the same
  search while it folds, or tapping the folding field, turns that stage around (`AppModel.resumeSearch`).
  `AppModel.openSearch` compares the mode you are in now, not the one the open search started in: the same mode keeps
  the stage and its text if the anchor matches too, the other mode gets a fresh stage through `searchEpoch`.
  On the phone the field rests just above the keyboard and results list upward from it, best match nearest the field.
  The Duo command bar keeps the field on top (#11094).
- SwiftUI builds a sheet or cover twice when it opens as search closes, so its `onDisappear` must not end shared work
  while its route is still showing (#15233).
- Glass Clarity is a slider from Frosted (0) to Clear (1) in hundredths, like Expo, and the stored value is kept as is.
  Standard (0.5) uses `Glass.regular` with a black shade behind the controls (28% in dark mode, 8% in light).
  The shade fades to zero at both ends. Below Standard, `Glass.regular` gets a frost veil. Above Standard,
  `Glass.clear` gets a veil that thins to nothing at Clear. Use `clarityGlass` or `materializedGlass` in
  `ArdiaDesign` for app glass. Reduce Transparency disables the slider and drops both shade and veil.
- Search never offers what is on the clipboard and never reads it, so no paste banner appears from search.
- Settings search finds single settings as well as pages. `SettingsItem` (`ArdiaSettings/Model`) declares each one
  once: its page, title, tile, search keywords and when it is shown. Pages draw them with `SettingToggle`,
  `SettingPicker`, `SettingsActionRow(_:)` or `.setting(_:)`, and `SettingsSearchIndex` reads the same list, so the
  Settings search field and the main search bar agree. A result's route is `setting:<name>`; opening it pushes the
  item's page, scrolls to the row and flashes it once. `SettingsItemTests` fails when a page gains a raw `Toggle` or
  `Picker`; rows that are not app settings (per-site, rule editors, lists) stay in its `unindexedControls` baseline.
- Bar Tint starts as Whole Bar on iPhone although the shared core's default is None, because the iPhone bar has always
  been tinted. `SettingsBridge.phoneDefaults` hands an unchosen value over as unset so the iPhone default applies (#11178).
- A link to an archived tab reads it on a worker, then shows it, or brings it back behind if the person has moved on
  (#14666). Any touch or text edit since the link counts, even one that only scrolls: `PersonWatch` sees them on the
  window. `AppModel` counts its own calls too, for VoiceOver, keys and Siri, unless the caller passes `by: .app`.
- Archive Inactive Tabs runs at launch, when Ardia comes to the front and when the interval changes
  (`LiveServices.archiveInactiveTabs`). The default stays Never, so nobody's tabs are archived until they pick an
  interval (#13832).
- Keep Playing in the Background defaults on. WebKit owns audio playback under the app's `audio` background mode.
  Leave the native audio session to voice search and Talk to Me. Setting its category to playback did not prevent
  WebKit from pausing inline video before the page went hidden (#4751). When Ardia resigns active, the isolated
  media script watches the playing inline video for 1.5 seconds. If it pauses in the 250 ms before the document
  goes hidden, the script requests playback once. Input, a pause command, an interruption, a lost audio route,
  turning Keep Playing off or returning to Ardia cancels the request. The page still receives visibility events.
  A site can pause playback and WebKit can refuse the request.
- Pop Out Video When Switching Tabs uses `media.autoPictureInPicture` and defaults on under Mini Player. It applies
  only to automatic pop-out inside Ardia. The bottom Mini Player controls audio only.
- On a tab switch, `MiniPlayerLayer` checks the browsing mode and space, then `WebPictureInPicture` takes the
  tab's WKWebView. The pager shows a snapshot until the page takes the view back and WebKit paints. Keep the
  floating tab loaded even while paused. The floating view crops the video and calls `requestPictureInPicture()`
  once. If the API is missing or WebKit declines, the in-app player stays visible. Returning to the tab or leaving
  the allowed scope cancels only that request in its original frame. Only manual pop-out can use the older
  `webkitSetPresentationMode` API because it gives no way to identify a late response.
- Page Zoom sets WebKit's view scale (`WKWebView.pageScale` in `ArdiaWeb/Host`, KVC `viewScale`, as Firefox and Brave
  for iOS do), not public `pageZoom`. On iOS `pageZoom` shrinks the page inside the width it already laid out, so
  zooming out leaves a blank strip on the right (#10426). The view scale lays the page out again at the new width.
  It is WebKit SPI, guarded by `responds(to:)` with a fallback to `pageZoom`.
- Leaving Ardia floats only a video playing full screen (video or element full screen). WebKit does that itself: its
  AVKit player exists only in full screen or full-screen standby, and it always lets AVKit start Picture in Picture on
  entering the background. An inline video has no such player, and asking it to float from the resign-active or
  scene-phase change races iOS (cancelled and paused, or a stuck mode with no window; #4845, #9637). Don't retry
  that. With Keep Playing off, leaving spares full-screen videos and pauses whatever hasn't floated 1.5 s later
  (`MediaDeparture`).
- `brightness` must stay the last step of Night Shade's page filter: WebKit otherwise turns some pages black (#15135).
- Hide Distracting Items (#8667) runs `ElementZapScript` in its own content world. The page reports the tapped
  element's selector chain up to the child of `body`; Swift owns the Wider/Narrower ladder, the undo stack and
  persistence (`HiddenElementStore`, backed by the core's `hidden_elements` table). Selectors are ASCII, at most 512
  bytes and never contain braces, `;`, `<`, `>`, a backslash, a backtick, `@` or comment markers (`ElementZapSelector`, matching
  `mobile-store`). Hiding injects one `<style>`; when page CSP drops it, matches get an important inline
  `display: none` and `data-ardia-zapped`. Private tabs apply saved rules but never write or clear them. Duo layouts
  leave the row out until the Duo surfaces host the zap bar. Hide, Undo and Show Hidden Items write through one serial
  chain per tab (`zapWrites`); the navigation read waits for it and rereads when an edit lands meanwhile, and a failed
  read (`nil`) keeps the current selectors.

- Peek is the first item of a link's long-press menu. It opens the link live (scroll, taps, forms, alerts, downloads) in a
  card over the page (`PeekStage`, `WebSession+Peek.swift`); the page underneath never moves. The card is a real
  `WebTab` marked `isPeek`: it uses the source tab's data store, so a private Peek stays in the private session, and it
  commits nothing to history or saved state while it is a Peek. Close (×, the dim, a pull down on the header, Escape)
  discards it. Open as Tab grows the card to the page frame, opens a tab with its address and hands that same `WebTab`
  to the new tab id (`adoptPeek`), so the page keeps its state and does not reload; only then is its visit committed.
  Selecting another tab, closing the source tab, leaving the page surface or opening search closes it. A Peek's own
  link menu has no Peek item. On Duo the card sits inside the page card (`PeekMetrics.duoMargin`) and Open as Tab
  grows to that card; a fold change keeps the Peek and lays it out again.

Security (every external input is untrusted)
- Every URL from typing, pasting, links, intents, widgets, extensions or sync goes through `validate_external_url`
  in `omnibox`. Typed or pasted `data:`, `blob:` and `file:` are blocked at the top level, and `javascript:`
  is blocked everywhere.
- An unsigned `ardia://open` is external input. Unsigned links downgrade voice and Incognito to a plain search and
  never auto-submit, and cannot restore an archived tab or read the outbox. Private tabs refuse the `ardia:` scheme.
  Plain search links always open a regular search and replace an open Incognito search with a new one.
- Widget and intent links carry `sig`, an HMAC-SHA256 over host, path and query with the app group key
  `link-signing-key`. The old bare `key=` file is deleted on load, so links signed with it count as unsigned.
- Widget titles, hosts and site icons are `privacySensitive`, so the Lock Screen and StandBy redact them while the
  iPhone is locked.
- Site icons come from the site itself (`FaviconLoader`), never a third party. The one exception is Google Docs,
  Sheets, Slides, Forms and Drawings: they share `docs.google.com`, so their icons come from Google's own image host,
  `ssl.gstatic.com`, without cookies (`shared_hosts.rs` in `browsing`). `Favicon` takes `isPrivate` with no
  default. Incognito requests and stores no icon and shows one only if a regular tab already loaded it. The core sends
  `IconsUnlisted` after every history delete, and both phones then drop the stored icons `History.listed_icons` no
  longer lists. It must list every row that draws a `Favicon`, so add new kinds of rows there. Icons and
  Reader images load only through `PageImageFetcher`, which allows public addresses on every redirect and DNS answer and
  caps sizes. `FaviconLoaderTests` fails on `URLSession.shared`, `AsyncImage` or a new file that opens a `URLSession`.
- Pasted and fetched sizes are capped. Research fetches check the resolved IP.
- `ardiaMedia` and the password scripts run in isolated content worlds. Password fill is main frame only, https
  only, origin checked, fills on tap, and is off in private tabs.
- Download names lose control, bidi and path characters and are length capped. https to http redirects are refused.
- A `.pkpasses` bundle opens in Wallet on iOS 27 and later (#20104). PassKit's archive initializers start there; its older
  one takes unpacked passes, so iOS 26 would need our own ZIP reader for page data. There a bundle opens in Quick Look.
- Ids come from the system random source. Secrets are zeroized in Rust and never logged. The log bridge passes only
  static codes.
- Copy Link from a private tab writes a local-only pasteboard item that expires after two minutes.
- The app switcher cover (`hidesPrivateContent`) also hides Incognito tabs still on screen after the mode is cleared,
  and a search switched to Incognito over a regular page. Keep that check out of `isShowingPrivate`, which also
  decides when Incognito downloads can be listed or removed.
- Copied and shared page links, and links dragged out of Tabs, the library and search, lose their trackers through
  `core.cleanLink` (`clean_url` in `crates/mobile`, the desktop's rule). `LinkPasteboard` takes only a
  `CleanLink`. Files, links that aren't http or https, and links dragged from inside a web page (WebKit's own drag)
  stay as they are.
  A shared summary's title goes through `core.cleanLinkTitle`, which cleans it only when the whole title is an address.

## Release

The native app ships to the shipping Expo app's App Store record and replaces it in place, so a release build is
always the replacement identity.

- `Config/release-contract.json` is what existing users depend on: team, bundle ids, products, app group, URL
  scheme, display names, extension points, background task ids and modes, alternate icon names, widget and control
  kinds, purpose strings and the keys Apple refuses in a default browser. `retiredFromExpo` lists what the native app
  drops on purpose.
- `scripts/release-parity.test.mjs` (Conventions CI, Linux, no Xcode) resolves the generated project's Release
  settings and plists under `ARDIA_IDENTITY=replacement` and holds them to the contract. While the legacy iOS project
  exists it holds the Expo project to the same contract, and checks that purpose strings, extension `NSExtension`
  dictionaries, export options and `release-ios` arguments match Expo's. Change the contract only with the owner's
  agreement: a changed bundle id, app group, scheme, icon name or widget kind strands existing users' data, links,
  icons or placed widgets.
- `spec/feature-matrix.json` and `tools/checks/parity-check.mjs` (Conventions CI) track Desktop ↔ iPhone ↔ Android feature,
  setting, and command parity. When adding or wiring a mobile setting or capability through `crates/mobile`,
  update its status in `spec/feature-matrix.json` and run `node tools/checks/parity-check.mjs`.
- `scripts/release-ios <build> [--version] [--unsigned | --no-upload | --development [--lab]] [--no-default-browser]`
  takes the Expo script's arguments and runs its checks, plus the identity in every bundle, extension points,
  background tasks, alternate icons, privacy manifests, per-extension dSYMs, the built-in filter lists
  (`scripts/check-content-rules`) and the app group in every signature. It
  rebuilds the Rust core, requires a clean tree and the generator's project, and stamps `ArdiaBuildCommit`,
  `ArdiaBuildDirty` and `ArdiaBuildSource`. `--unsigned` needs no Apple account and sends nothing.
- The built-in ad, tracker and cookie banner lists come from a `ContentRules` folder in the app bundle
  (`LiveServices.bundledListIds`). The Ardia target's `Stage Content Rules` build phase runs
  `scripts/stage-content-rules`, which builds the pinned uBlock Origin Lite rules with
  `crates/app/resources/ubol-webkit.sh` (the Mac app's converter) and copies the `.rules` files of the lists it
  enables by default plus `annoyances-cookies`. A Release build fails without them, a Debug build warns, and without
  the folder Block Ads falls back to the few dozen hosts in `BuiltInBlockRules.swift`.
- WebKit refuses a whole group for one bad rule, so `ContentBlocker` finds the bad ones, builds the group again without
  them and Settings shows how many were left out (#15501). `manifest.json` keeps their hashes until the iOS version changes.
  Blocking rules a search had no checks left for are left out of their own list until the next list edit. Exceptions it
  didn't get to stay in, because every list needs them.
- The `release` job in `release-mobile.yml` archives this app on GitHub's `xcode-27` runner. Keep its
  `DEVELOPER_DIR` identical to the `ios` job in `_mobile.yml` when updating Xcode (#19426).
- Both apps ship under one App Store record, so their release inputs live here and both `release-ios` scripts read
  them: `scripts/asc.mjs` (App Store Connect: next build, wait, public link, testers, certificates, preflight, listing,
  App Review) and its test, `scripts/check-privacy-keys`, `Config/release-version`, `Config/first-iphone-only-build`,
  `Config/TestFlight-WhatToTest.txt` and `store/`.
- `asc.mjs preflight`, `listing` and `app-store` take `--app native | expo` (default `native`, via `SHIPPING_APP`).
  `expo` reads the old Expo project, which is gone, so it works only with `--ios-dir` pointing at an old checkout.
  `native` reads `Config/Ardia-Info.plist`, `App/PrivacyInfo.xcprivacy`, `Config/Ardia-DefaultBrowser.entitlements`
  and the app target's resolved `TARGETED_DEVICE_FAMILY`, and never an Expo file. The pins come from `Config/` for
  both apps.

## Contracts between modules

- `CoreServices` (`ArdiaShell/Core`): what the shell needs from the core. URL validation and display, tab snapshots
  and actions, outbox ingest, sync cycles, checkpoint, memory trim, close, the event stream and `omnibox`.
  `ArdiaRuntime.LiveServices` implements it. Previews and demos use in-memory fakes.
- `SearchAnchor` (`ArdiaDesign/Contracts`): where the search stage grows from. `SearchAnchorID` covers address,
  barPlus, startPlus and deckPlus. Each anchor reports its frame, shape and glyph, and the stage morphs out of it.
- `DeckTransition`: the pull from a page into the deck and opening a card back. Phases, progress and pose, with
  `beginPull`, `updatePull`, `endPull` (returns deck or page), `cancelPull`, `openCard` and `finish`. Injected through
  the `deckTransition` environment value.
- `PageCommands`: what the bar and page menu can ask of the current page (find, reload, stop, back, forward, share,
  reader, zoom, desktop site, print, summarize) plus `pageInfo`. `WebTab` implements it.
- `TabSnapshotProviding` (`TabSnapshots.swift`): `snapshot(for:)` and a `revision` that bumps on change. Injected as
  `tabSnapshots`. Backed by `TabSnapshotStore` in `Caches/TabSnapshots`. Private snapshots stay in memory.
- `TabGrouping` (`ArdiaShell/Contracts`): local tab groups and Tidy Tabs for the deck and the Duo sidebar, injected as
  `tabGrouping` and implemented by `DeckModel`. Groups live in the core (`tab_groups`, `tab_group_members`); private
  groups stay in memory, nothing syncs, and Tidy only files loose tabs into new groups or groups Tidy made earlier.
- `PageMenuSource` (`ArdiaShell/Contracts`): the page menu's data, implemented by `LivePageMenuSource`. `refresh()`
  runs when the sheet opens and loads what facts can't read synchronously (Reading List membership).

## Launch arguments for captures

These are read only when `ArdiaTestBuild` is YES (the Debug configuration). Release builds ignore them. Most are
`-Key value` pairs.

- `-ArdiaDemo YES`: demo data. `-ArdiaNoCore`: run without the Rust core. `-ArdiaLaunchTrace`: log launch timing. These two take no value.
- `-ArdiaSurface start|browsing|deck`, `-ArdiaColorScheme light|dark`, `-ArdiaOnboarding YES`, `-ArdiaToast <text>`
  (32 characters at most).
- `-ArdiaOpenSheet settings|settings:<page>|archive|spaces|history|bookmarks|readingList|downloads|pageMenu`.
- `-BrowseQuery <text>` and `-ArdiaSearchFrom address|plus|start|deck` open the search stage. `-BrowseIncognito YES`.
- `-ArdiaDeck <steps>` (comma list: `many[:n]`, `one`, `two`, `empty`, `incognito[:n]`, `grid`, `spaces`, ...) and
  `-ArdiaLibrary <steps>` script the demo deck and library. Read `DeckDemoPlan.swift` and `LibraryDemo.swift` for the
  full list.
- `-ArdiaPageURL <url>`, `-ArdiaFind <query>`, `-ArdiaPageOverlay <name>`, `-ArdiaBrowseDelay <0-60 s>` stage the
  browsing screen (`BrowsingLaunch.swift`).
- `-ArdiaTracePageFrames` logs timing only for ordinary foreground pages. For chart stalls, launch with
  `-ArdiaSurface browsing -ArdiaPageURL https://artificialanalysis.ai/ -ArdiaTracePageFrames`, scroll through the
  charts during the first 15 seconds and record the screen. Repeat on the same device with
  `-ArdiaSkipDataDetection` to isolate WebKit's automatic text linking. Alternate the two configurations.
  Compare response start, DOMContentLoaded, load completion, first sampled frame and longest callback gap in `ArdiaFrameTrace`
  with the recording. A zero load end means the event had not finished when sampled. Missing timing data is -1.
  Animation callbacks alone cannot verify tile painting. Hiding the document drops the sample.
- `-ArdiaDuoCanvas wide|split` forces the iPhone Duo's wide or half-folded layout. It draws in a 669 by 951 canvas
  when that fits the screen, and in the whole screen otherwise (the open Duo's 951 by 669 window).
- `-ArdiaSystemScreen share|share-many|share-mac|share-not-paired|share-offline|share-links|share-refused|action|widgets|lock-screen|design-system`
  shows the extension and widget screens inside the app. `design-system` opens the Design System gallery, which test
  builds also show under Settings → About → Debug.

## Known gaps and what is not verified

- Pairing with a real Mac end to end, the QR scanner and Face ID on a device, and widgets placed on a real Home Screen
  have not been tested on hardware. Only the simulator and unit tests cover them.
- Whether a reinstalled Expo build reads sync state that the native app has advanced (`chainSeen`, applied ranges) is
  not tested.
- A signed in-place upgrade over Expo and rollback to Expo have not been tested end to end on a real device.
- Expo's `com.ardia.browser.ios.share-outbox` processing task and `processing` background mode are not carried
  over. What iOS does with a request Expo had already scheduled is untested.
- `_mobile.yml` builds the app and runs `ArdiaUI` on macOS and `ArdiaRuntime` on an iOS simulator.
  One simulator runs all of `ArdiaRuntime`: each new simulator keeps 12 cores busy for over a minute while it sets
  itself up, so splitting the suites over three was slower and made tests time out. Six suites that load pages run at
  once (`PageTurns`), so give a page suite over about 30 s a second suite. Suites that clear website data run alone,
  after the waiting page suites. The job fails unless as many tests passed as there are `@Test` declarations (#18388).
- A page test shows its tab in a `PageWindow`. WebKit treats a web view outside a window as background work and may
  suspend its processes when the Mac is busy; the load then never ends, however long the test waits (#18388).
  `tools/checks/invariants/iphone-pages-in-a-window.mjs` rejects a page suite or download test without one (#18473).
- A test that needs WebKit to lose the page it kept answers WebKit only after the website data is gone, as
  `LosesKeptPage` does. A clear that merely starts at that moment can come too late, and then nothing is lost (#18388).
- Intel and `x86_64` simulators are unsupported (arm64 slices only).
- The Search widget's `SearchWidgetConfiguration` moved from the widget extension's module into `ArdiaSystem`.
  Whether iOS keeps a placed Search widget's settings across the upgrade is untested.
- Swift releases the recovery phrase string without wiping its backing buffer; `pendingEntropy` bytes are zeroed before clearing.
