# Ardia for Android

The native app uses Compose, WebView and the Rust mobile core. The default build installs as Ardia Rust
(`com.shivamhwp.ardiarust`), beside the released app. `android-release.yml` ships this app as
`com.ardia.browser.android`, in place of the older Expo app.

## Page engine

Ardia draws the browser controls in Compose. The shipping app uses Android’s Chromium-based WebView.
The [embedded Chromium preview](engine/chromium/README.md) uses a separate debug package and profile.
Android selects the provider, which can receive updates independently of Ardia. This keeps a second
copy of Chromium out of the APK, but the web features available depend on the phone’s provider.

Chromium Checker can report 131 even on a newer WebView. Its
[Chromium 132 checks](https://github.com/wavebox/chromium-checker-site/blob/master/src/detector/descriptors.js#L380-L394)
require [`navigator.devicePosture`, which Android WebView lacks](https://caniwebview.com/features/web-feature-device-posture/).
The [detector](https://github.com/wavebox/chromium-checker-site/blob/master/src/detector/index.js)
stops at the version before the first failed check.

Typing `ardia://version` or `chrome://version` in the address field opens the same native About screen.
These shortcuts don’t expose Chrome’s internal pages or register new links for other apps.

## Build

From the repository root, run `cd apps/android`, then
`./gradlew :app:assembleDebug :app:testDebugUnitTest :engine:testDebugUnitTest :design:testDebugUnitTest :ardia-mobile:testDebugUnitTest`.
Use `-Pardia.core.abis=arm64-v8a` for a phone or `-Pardia.core.abis=x86_64` for an Intel emulator.
`-PardiaBuildRoot=<absolute-directory>` redirects Gradle output.

The engine and app share Kotlin sources, the design module (`ardia-design`), the launcher, system and shortcut
resources (`res-launcher`, `res-system`, `res-shortcuts`) and the development key from `mobile/shared/android`.
The seeded Material palettes come from `mobile/shared/src/materialSchemes.ts`. The build reads nothing from
`apps/phone`.

## Shared tests

Tests of Kotlin shared from `mobile/shared/android` stay in `mobile/shared/android/src/test`.
`mobile/shared/android/test-modules.json` says which module compiles each one: `app`, `engine`, or `uncompiled` when no
module compiles its subject. A test goes with the module that lists its subject. `engineSupport` names main sources only
the engine's tests need. Run one class with `./gradlew :engine:testDebugUnitTest --tests '*LoginStoreTest'`.
`scripts/ci/mobile-tests-run.test.mjs` fails when CI runs a Kotlin or Swift test file nowhere, and `boundaries.test.mjs`
fails when a boundary row cites a test CI doesn't run. Robolectric uses the Android images named in
`apps/android/build.gradle.kts`, so a new `@Config(sdk = ...)` level needs its image added there.

## Test an upgrade

Use a disposable profile. Install an Expo development build as `com.ardia.browser.android.dev`, create
tabs, history and settings, then build with `-PardiaUpgradeTarget=dev` and install the APK as an update.
That build signs with the public Android debug key in `mobile/shared/android/debug.keystore`, the same key
as the Expo development build, so Android accepts the update. Default and store builds don't use it.
Uninstalling first deletes the data under test.

The native app reads a staged copy of `files/SQLite/browser.db` and its journal. It imports open and
archived tabs, tab state, history and supported preferences. It also carries over blocking preferences
and copies tab pictures. A newer schema stops the upgrade. An interrupted import needs its source
to finish. A corrupt source can be retried after repair.

If Expo runs again, the next native launch checks the database and its journals for changes.
It recovers newer tabs, their saved state, visits and supported settings that still match the
previous import in the native app. It keeps native edits and ignores changes to older Expo tabs.
Recovery uses creation times and visit IDs, so a clock change or a restored older tab can leave
records behind. Native changes never flow back to Expo. Both apps can change WebView cookies and
site storage. Keep a separate copy of the original profile. A downgrade is not a supported backup.

A readable Expo pairing carries over its device ID, folder or Drive account, encrypted state and
pending journal. The native app keeps the original files and folder grants. If the two copies
diverge, the inbox has unapplied work or a safe handoff cannot be verified, sync pauses. The
browser remains usable. A lost key can require pairing again, which cannot recover unsent edits.
Use a disposable pairing to test this. Check the device list and pending changes after a restart.

With usage sharing enabled on a store release, compare `legacy_sync_migrated` with
`legacy_sync_held`, `legacy_sync_lost` and `legacy_sync_retiring` in the daily counts.
These count migration outcomes and retries, so they do not measure unique phones.

## Optional features

- Pair by scanning a Mac code or entering a recovery phrase. Select a sync folder or configure Drive with
  `ARDIA_RUST_GOOGLE_DRIVE_ANDROID_CLIENT_ID` for the development build. Register the exact package and
  signing certificate in the same Google project as the Mac client.
- When choosing the parent of both sync folders, an unreadable `Ardia Sync` stops the search. A readable, empty
  `Ardia Sync` still allows `Netnyahoo Sync` if it contains sync data (#19413).
- A sync folder that belongs to another app, such as Nextcloud, is written under the final name, never renamed or
  replaced, and read back only after that app reports a size (#18486). Nextcloud uploads after the file is closed: a
  rename before that leaves an empty file on the server, and a read downloads the empty copy over the new one. Only the
  phone's own storage gets a hidden temporary file and a rename.
- Once the bytes are handed to such an app, the file stays, also when sync stops or can't confirm it in time: the app
  finishes the upload. Removing it during the upload makes Nextcloud drop the uploads queued behind it, which leaves
  those files empty. Only a file that comes back with other contents is removed.
- Only a sync key that is gone or damaged asks people to set up sync again. A key or `pairing.json` that is there but
  can't be read is tried again each minute, with Connect still on screen in case the pairing never can be.
  Connecting anyway still retires the old device: its id is taken from the name of its sync key file.
- Lists of old sync devices are newest first and `SyncPairing.uniqueIds` keeps the first 16, so the oldest are forgotten.
- Stop Syncing runs in the app's scope, not the page's, and takes turns with connecting and renaming on one lock.
- Password filling requires a compatible WebView, synced logins and device authentication.
- Browse for Me and Pinch to Summarize can use a connected ChatGPT plan. Reader supports images, text
  sizes, typefaces and themes.
- To enable Talk to Me, run `scripts/mobile/phonon/build-phonon-android --abi arm64-v8a --print-dir` from
  the repository root. Pass the printed directory as `-PardiaPhononDir=<directory>` and select the same
  ABI when building. The APK includes the engine and its third-party notices.
  Its choices live in the Rust settings. The old `talk_to_me` copies stay until a later launch finds them there,
  because settings are written in the background (#14446). Only turning it off removes that copy at once.
- Usage sharing is optional. Only a release build with the store package can send reports. General
  settings lists the fields under What's Sent.

## Interface styles

Classic is laid out like the iPhone app and drawn with solid fills. Its bars are separate floating shapes with the page
between them, where Material 3 joins the controls in one capsule. The buttons and their order are the same in both
(#13308).

Classic draws no shadows: bars, cards, menus and floating panels have a thin edge instead (#15211). Take a surface's
shadow from `liftOf` or `Modifier.lifted`, which only raise it in Material 3.

## Address field

The app never writes into the address field while someone types: text the keyboard didn't send restarts its connection,
which drops letters on their way. Only a tap or a key that uses the completion writes. A completion is drawn after the text, a keyword that opened its search stays in the
field, hidden, and screen readers get only what was typed (#13688).

## Uploads

Ardia offers the camera for JPEG photos and MP4 videos, including image and video wildcards. Other uploads
open the file list without asking for camera access. One extension the phone can't name opens the list to every file, because Android would
otherwise hide files the site accepts (#16319).

## Tabs in use

A page counts as using the camera or microphone from the moment it is allowed to until its document ends, even
after a call is over, because WebView doesn't report when a page stops capturing (`PagesInUse`, #13855). Such a page, or one
playing an audio or video element aloud, is also never unloaded for memory (#14406). Sound made only with Web Audio
isn't heard (#13833).

## Pictures of tabs

A tab's picture is a file in `files/pictures`. Pictures of Incognito tabs stay in memory (`PictureShelf`), and every
start deletes picture files that no open or archived tab owns.
The tab switcher never shows an Incognito tab's picture: its card draws the Incognito eyes, as on iPhone (#19265). The
picture is for opening the switcher and swiping between tabs.

## Retrying a download

Retry opens the address in a background tab. `DownloadRetries` remembers which failed download the tab is for. Once the
tab asks for the file it closes again and leaves the Archive, unless it showed a page before. The failed row goes when the
retried download starts, not at the tap, so a declined retry can be tried again. iPhone does the same (`DownloadRetry.swift`),
but keeps the last Incognito tab open: closing it ends Incognito, which deletes its downloads.

## Finding a download's file

A Downloads row finds its file by name, then size, then the time it was made (`saved_file` in
`crates/mobile-store/src/downloads.rs`, shared with the iPhone). The size counts only if every listed row with that
name has the same number in `received_bytes` and `expected_bytes`. Two rare cases are accepted (#17898), since telling them
apart would need a new saved field:

- Rows from before #17898 can hold a length the server announced wrongly. If such a row's file is exactly as long as another
  row with its name says, the other row opens it, whether that row's own length is right or wrong.
- A file that was edited to exactly the size of another download with its name opens from that download's row.

## Download addresses

Clearing history or Clear Data on Exit blanks the addresses of the downloads it covers, and a finished download keeps only
its site. A blanked address stays blank when that download ends, so Retry on it only says to download the file again from its
page (#15935).

## Deleting a site from History

"Delete All Visits to This Site" deletes every page whose host is the one the row shows, in all Spaces: `www.`, http or
https and the port make no difference, and other subdomains stay (`urls_of_site` in `crates/mobile-store`).
`deleteUrls` takes exact addresses and is only for removals that come from sync (#16480).

## System entry points

The share sheet, Quick Settings tiles, the Search and Mac Tabs widgets and `ardia://` links match the Expo app.
Links signed with the key in `no_backup/link-key` act right away. Unsigned `ardia://` links only open the search
field. The Mac Tabs widget and `ardia://mac-tabs` follow `ardia_sync_offered`. The share sheet and widgets read
`files/System/snapshot.json`. Sends the sheet couldn't finish stay in the `ardia-share-sends` preferences and retry
when sync next connects, for up to a day. Expo's snapshot, queue and pinned page shortcuts carry over.

## Copied and shared links

`copyLink`, `shareLink` and the tab export in `ui/` drop trackers with the core's `cleanUrl`, the desktop's rule.
Shared titles go through its `cleanLinkTitle`, which cleans a title only when all of it is an address. If the
core can't load, the link goes out as it is. `conventions.test.mjs` lists every place that writes to the clipboard or
share sheet on both phones and fails on a new one.

## Release

Two distribution targets share `com.ardia.browser.android` and disable debug builds and debug signing:

- `-PardiaUpgradeTarget=store` builds the direct GitHub Releases APK (`--format apk`) with `REQUEST_INSTALL_PACKAGES`
  and the in-app GitHub updater (`AppUpdates`).
- `-PardiaUpgradeTarget=play` builds the Google Play App Bundle (`--format aab`) with `REQUEST_INSTALL_PACKAGES`,
  `AppUpdateInstallReceiver`, and the in-app GitHub updater stripped so Google Play owns updates.

Both need `-PardiaVersionName`, `-PardiaVersionCode`, `-PardiaCommit`, the Phonon directory and matching ABIs. For
Drive use `ARDIA_GOOGLE_DRIVE_ANDROID_CLIENT_ID`.

Releases go through the Android Release workflow (or the paired Mobile Release workflow for iOS + Android in parallel):

- `mode: dry-run` / `draft` builds, signs (`sign-release-apk`), checks (`--updater required` on draft) and attaches
  `Ardia-<version>.apk`, `.apk.txt` and `.apk.sha256` to a draft prerelease `android-v<version>`.
- `mode: play-dry-run` / `play-release` builds a stable Google Play `.aab`, signs (`sign-release-aab`), checks
  (`--updater forbidden`, verifying `REQUEST_INSTALL_PACKAGES` is absent) and uploads `android-play-<version>` as an
  artifact.
- `scripts/release-plan` turns the version into the versionName and versionCode with
  `apps/android/scripts/android-version.ts` and refuses any version at or below a published `android-v` tag.
- Publishing the draft points ardia.dev at it: `android-site.yml` starts a site deploy from `main`, and every site
  deploy from CI runs `site-version.mjs --published`, which picks the newest published stable `android-v` release
  whose APK is uploaded. GitHub runs the workflow from the release's own commit, so for a tag older than
  `android-site.yml`, or after deleting or unpublishing a release, run `gh workflow run deploy.yml -f service=site`.

To build and check a release locally, start from a clean checkout of the commit:

```sh
apps/android/scripts/build-release-apk /tmp/ardia-android --version 1.1.0
apps/android/scripts/sign-release-apk /tmp/ardia-android/android-1.1.0.apk /tmp/ardia-android/Ardia-1.1.0.apk
python3 -I apps/android/scripts/check-release-apk /tmp/ardia-android/Ardia-1.1.0.apk --commit "$(git rev-parse HEAD)" \
  --version 1.1.0 --signer <certificate SHA-256> --updater optional
```

Sign a local build only with a throwaway key, never the release key. Verify migration, pairing and rollback on a
disposable profile before publishing an update.

## In-app updates

Store builds update themselves the way the Expo app does. A build checks GitHub for a newer `android-v` release
when its `ardia_release_version` string is stamped and it isn't a debug build. A stable install only takes stable
releases. Settings › About shows the update. Tapping Download hands the APK to DownloadManager. Before installing,
Ardia checks the APK against the release's `.sha256` file and GitHub's digest, then asks Android's installer to
confirm. The download, checksum and install code is the Expo app's `AppUpdateHandoff.kt` and
`AppUpdateInstaller.kt`, shared from `mobile/shared/android`. `REQUEST_INSTALL_PACKAGES` and the install receiver
are declared only in `src/store/AndroidManifest.xml`, so default and dev builds can't install packages.

With usage sharing on, the `app_update_*` daily counts are the same as the Expo app's.
