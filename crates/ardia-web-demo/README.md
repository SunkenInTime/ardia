# Ardia web demo

The demo runs Ardia’s GPUI browser window on WebAssembly with an in-memory host.
The app owns the sidebar, favorites, folders, profiles, gestures and split layout.
The browser hosting the demo supplies the web views. Each view is positioned using
the same page slot measurements and overlay cutouts as the desktop application.
While a tab is dragged over a page, the split preview is drawn above the web views.
Each page keeps the size Ardia lays it out at, and its slot clips it, so a pane
slides without reflowing the page. Browsers report no trackpad phases, so
[web_views.js](web_views.js) works out when a sideways swipe begins, lifts and
glides, and the profile pager follows the fingers. The demo has one window, so a
tab dropped in the middle of a page splits to the nearest side.

The desktop checkout stays unchanged. The preparation script exports Ardia
`47650300bb7c05c86711faec46a220af837db2c3` and uses its locked version of
`gpui_web`. It adapts the platform APIs, clocks and native dependencies inside
that export. The web target excludes the native Chromium engine and shell runtime.
The site dev server launches a separate headless Chromium process on demand
for pages that restrict framing. This is local development infrastructure.
The static production site still uses its published GPUI module.

## Run locally

Use a full Git checkout that contains the pinned commit. Run from the repository
root with Python 3, Git, tar and rustup. Use a new staging directory each time
you prepare the source.

```sh
(cd apps/site && pnpm install --frozen-lockfile && pnpm exec playwright-core install chromium --only-shell)
rustup toolchain install 1.100.0 --profile minimal --target wasm32-unknown-unknown
cargo +1.100.0 install wasm-bindgen-cli --version 0.2.130 --locked
python3 -B crates/ardia-web-demo/prepare.py . target/wasm-source
(cd target/wasm-source && CARGO_PROFILE_RELEASE_LTO=false cargo build --release --target wasm32-unknown-unknown -p ardia-web-demo)
python3 crates/ardia-web-demo/package.py target/wasm-source/target/wasm32-unknown-unknown/release/ardia_web_demo.wasm
```

Start the [site dev server](../../apps/site/README.md). Open
[`/demo/?candidate&embed`](http://localhost:4321/demo/?candidate&embed) and
check browser startup, switching profiles in both directions, selecting tabs,
opening folders and opening the command bar. Packaging generates a hashed JS
and WASM pair and a loader with the module’s SHA-256 integrity value.

To use that build throughout the dev server, run
`cp target/ardia-web-demo/candidate.html target/ardia-web-demo/active.html`
and reload the homepage. Remove only the active loader to revert. The
[`?release` route](http://localhost:4321/demo/?release) always serves the
published build. No generated modules go in the source tree.

## The homepage story

The homepage opens the demo with `&story`. That seeds the Kyoto tabs, preloads
their pages and reports the sidebar's state with every layout: profiles, tabs,
splits, folders, row positions and the current drag. After each report,
[demoStory.ts](../../apps/site/src/scripts/demoStory.ts) picks the next step
from what is really there, never from a fixed script, and draws it in
[DemoNotes.astro](../../apps/site/src/components/DemoNotes.astro), a layer over
the whole demo. If the story's own tabs are gone, it points at another tab.
Clicking a note performs its step. A note hides while a menu, the command bar
or a drop zone is open, and while a visitor reads the page under it.

On touch, [web_views.js](web_views.js) turns a drag toward the page, or a press
and hold, into a tab drag. A search in the story opens Google's results. A site
that blocks embedding keeps the app's placeholder.

`restart_story` puts the seed back. Without `story`, the changelog gets its own
tabs. The small pictures on the drag card are in
[assets/previews](assets/previews).

## Change tabs and pages

Edit [seed.rs](src/seed.rs) for profiles and [sites.rs](src/seed/sites.rs)
for public URLs and icons. [pages.rs](src/pages.rs) sends GPUI's visible
page slots to [web_views.js](web_views.js). Only seeded pages are eligible,
plus the short list of embeddable sites in `address` during the story.
The Ardia pane uses the site's own Hero component. Other sites load their
original URLs. Directly embeddable pages use an iframe. For the remaining
pages, [the local renderer](../../apps/site/scripts/demo-renderer.mjs)
creates a fresh, signed-out Chromium context for each tab. It streams the
live viewport to the slot and dispatches pointer, wheel and keyboard input.
The dev server accepts WebSocket sessions only from its own loopback origin,
and resolves page keys against the seed. Closing a tab disposes its context.
A hidden tab keeps its document and stops streaming.

The demo is for public browsing. Chromium restricts top-level navigation to
the starting origin and disables downloads and popups. Do not enter credentials
or private information. Site permissions, sign-in prompts and access denials
still apply. The stream carries no audio. A public deployment would need a
separately operated and isolated browser service.

For Rust iterations, copy the changed crate sources to the staging directory
and repeat the build and packaging steps. Changes to the web view adapter or
[input client](../../apps/site/scripts/demo-client.js) require only repackaging
and reactivating. The renderer runs in the site's Node process.
