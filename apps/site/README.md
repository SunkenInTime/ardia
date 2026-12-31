# [ardia.dev](https://ardia.dev)

The Astro site has its own lockfile. With Node 24 and pnpm 12 installed, start at the repository root.

```sh
cd apps/site
pnpm install
pnpm dev
```

Open [localhost:4321](http://localhost:4321/). Check changes with `pnpm test`, `pnpm check` and `pnpm typecheck`.
`pnpm build` writes static files to `dist/`. Inspect them with `pnpm preview`. `SITE_URL` sets the canonical origin.

## Feedback, donations and sponsors

Run `pnpm test:server` from this directory. For local feedback testing, run
`node server/server.mjs --local .local` and point the app or CLI at `http://127.0.0.1:4319`.
See [the feedback contract](../../spec/feedback.md) for the endpoints and storage layout.

The deployment artifact in `infra/site/dist` contains separate `html/` and `server/` directories.
Only `html/` goes into the nginx document root. The container stops if either nginx or Node exits.

## Local previews

| View | URL |
| --- | --- |
| Christmas | [December 25](http://localhost:4321/?winter=2026-12-25) |
| Regular meadow | [January 1](http://localhost:4321/?winter=2027-01-01) |
| Windows on Arm | [Desktop downloads](http://localhost:4321/?nndevice=other&nnos=windows&nnarch=arm) |
| Android | [Phone downloads](http://localhost:4321/?nndevice=phone&nnos=android) |

The [winter scene](src/scripts/season.ts) follows the visitor’s local date. Only the dev server accepts
`?winter=YYYY-MM-DD`. [Device.astro](src/components/Device.astro) accepts platform overrides on localhost.

Scrolling scales the homepage hero into the content area of the interactive Ardia demo.
The first sidebar interaction reveals the selected GPUI page. The same WebAssembly instance
keeps its active tab and profile when you scroll back to the hero and return to the demo.
The browser then scrolls away and all later sections keep their normal layout.
With a mouse, the demo stays a still picture with its first note until the visitor
stays on it for 2.5 seconds, reaches for the sidebar, clicks, or presses a key. Its
files download once the visitor moves or scrolls, and a click made while it starts is
replayed. Selecting Demo starts it right away, and touch devices start it on scroll.

The still is `src/assets/demo/story-sidebar-*.webp` and the first note comes from
[demoOpening.ts](src/data/demoOpening.ts). Update both when the Rust seed's opening
tabs, folders or row positions change, or the sidebar will jump as the demo starts.
With reduced motion or without JavaScript, the page keeps its normal document flow.

The [GPUI web demo](../../crates/web-demo/README.md) builds the browser
from pinned Ardia sources for the dev server. Its profiles and sidebar layout
come from the [Rust seed](../../crates/web-demo/src/seed.rs).
GPUI measures each visible page. On the dev server, the host opens original
URLs directly or runs them in isolated local Chromium sessions. Install the
headless browser with `pnpm exec playwright-core install chromium --only-shell`
in this directory. Sessions run only on loopback and use temporary profiles.

Without an active local build, the site uses the integrity-checked
[web-demo-v1 release](https://github.com/ardia-browser/ardia/releases/tag/web-demo-v1).
Only this older release needs the homepage's Browser Layout menu selection
to put the address bar in the sidebar.

The demo uses a solid ink-blue backdrop and a light frame. In development, open
[`?palette#demo`](http://localhost:4321/?palette#demo) and switch between Browser and Backdrop to compare
ten browser gradients with ten independent painted backgrounds. Select a swatch or use
the arrow keys. Share both choices with [`?palette&chrome=aurora&theme=fjord#demo`](http://localhost:4321/?palette&chrome=aurora&theme=fjord#demo).
The browser previews use a CSS layer clipped to the demo chrome. They leave the embedded
page and native Ardia preferences alone.

Dev builds currently cancel installer and file download clicks so the press animations can be tried
repeatedly. The links still point to their real destinations.

## Site design system

[Base](src/layouts/Base.astro) loads the site styles. The [component directory](src/components/) is flat.

| Responsibility | Components |
| --- | --- |
| Controls | Button, CopyCommand, SegmentedControl, Tooltip, SiteHints |
| Shell and documents | Header, Footer, Legal, NotesBody |
| Downloads | DesktopDownload, DesktopIcon, Device, DownloadButton, DownloadLabel, DownloadPicker, InstallCommands, MacOnlyNote, PcNote, ProcessorMarks, SendToMac |
| Artwork | Hero, Plate, SeasonBackdrop, Shot |
| Sections | Bench, Closing, ComputerUse, Contributors, Donate, Faq, Showcase, Sponsors, UsedBy, Voices |

Use the [site control styles](src/styles/site-controls.css) for floating panels and selectors.
[Global styles](src/styles/global.css) supply the seasonal palette, fonts and paint textures.
Shared spacing comes from [the platform tokens](../../spec/design-tokens/tokens.json). The
[CSS export](src/styles/design-tokens.css) is generated.

| Element | How to style it |
| --- | --- |
| Page layout | Put a plain `<section>` or `<article>` directly in `<main>`. It and the site footer get the same centered width and side gutters automatically. Skip the wrapper and keep column gaps on `--column-gap`. Use `.page-grid` for 12 columns. Combine `.page-grid.split-section` with `.split-heading` and a definition list for a sticky heading and stacked mobile layout. |
| Section spacing | `site-layout.css` pads every section. Never set it in a component. Use `--section-head` between a heading group and its content, and `--section-stack` between a title, its subtitle and its buttons. |
| Content card | Use `.surface-card` inside a painted section. Add `.dark` on night sections to switch washes, outlines and focus colors. |
| Floating panel | Add `.paper-panel` for the textured background, ink, rounded corners and shadow. Set position, width and padding in the component. |
| Tooltip | Give [Tooltip](src/components/Tooltip.astro) a unique `id` and an accessible `label`. Put the description in the default slot and use the optional `trigger` slot to replace the info icon. The pointer and animation origin follow the trigger when the tooltip flips or shifts near a viewport edge. |
| Existing targets | Add `data-hint` to an existing button, link or chart mark. [SiteHints](src/components/SiteHints.astro) reuses the Tooltip panel on hover and keyboard focus. Keep accessible names and descriptions on the target itself. |
| Segmented selector | Use [SegmentedControl](src/components/SegmentedControl.astro) with a unique `name`, a `legend`, `options` with keys and labels, and an initial `value`. The default has soft corners. Use `shape="pill"` for round ends, `size="small"` for a compact track with 44px targets, and `inverse` on dark surfaces. |
| Control | Use `--control-height` or `--control-height-small`, `--radius-control` and `--surface-ring`. Use `--radius-pill` for fully rounded ends. |
| Keyboard focus | The default outline follows the focused element’s radius. For an enlarged hit target, put `outline: var(--control-focus)` on its visible face with `outline-offset: var(--focus-gap)`. Use `--focus-inset` inside clipped controls. Set `--focus-color` on inverse surfaces. |
| Navbar | [Header](src/components/Header.astro) stays transparent at every scroll position. For artwork behind the navbar, use `.navbar-underlay` on the opening section and add `var(--navbar-height)` to its top padding. Use `.paint.dark` on dark sections for light navigation text. |
| Navbar mark | The site uses Painted Default and switches to Painted Midnight with `:root[data-nightly]`. The two 80px PNGs in [site assets](src/assets/) come from the matching [desktop icons](../../crates/app/resources/app-icons/). The press kit keeps the official winter tile. |
| Navbar actions | Use [Button](src/components/Button.astro) with `variant="ghost"` for quiet actions. The group sets the gap, radius and inset. Buttons keep a 44px target even when the visible surface is smaller. |
| Download | Use `variant="download"` with [DownloadLabel](src/components/DownloadLabel.astro) for a compact action that follows the selected channel. The `--download-*` tokens define its size, texture and colors. Use [DownloadButton](src/components/DownloadButton.astro) for a specific installer so its color follows its own release channel. |
| Interaction | Use `--control-wash` for a light tint, `--control-hover` for stronger emphasis and `--control-motion` for transitions that respect reduced motion. |

[Donate](src/components/Donate.astro) and the [changelog](src/pages/release-notes/index.astro)
use the same radio group and sliding highlight. Keep placement and content changes in the caller.
[DownloadPicker](src/components/DownloadPicker.astro) uses the expanding icon variant inside a shared tray.

[Layout styles](src/styles/site-layout.css) are shared across routes. Import [guides](src/styles/guides.css),
[benchmarks](src/styles/benchmarks.css) or [release notes](src/styles/release-notes.css) with the
templates that use them. [Paint bands](src/data/paint.ts) provide the background and contrast-adjusted
inks for each section. Add `.continue-paint` to carry the final color into a following section with the same band.

Use [InstallCommands](src/components/InstallCommands.astro) for platform install instructions and
[CopyCommand](src/components/CopyCommand.astro) for individual commands. Keep other copy and
navigation actions with their existing components.

## Releases

Add [release notes](src/content/release-notes/README.md) in `src/content/release-notes/<version>.md`.
The app opens `/release-notes/#<version>` after updating. After publication, follow the
[release guide](../../.agents/guides/releasing.md) to refresh [download versions](src/data/release.json),
the root README and Nix pins. A skipped platform keeps its previous download.

## Screenshots

Replace files in [src/assets/shots](src/assets/shots) with 2× transparent captures from a
[hidden test instance](../../.agents/guides/verification.md). Keep filenames and check each
[mobile crop](src/components/Shot.astro). Astro generates the smaller sizes.

With the dev server running, refresh meadow posters using
`node scripts/hero-posters.mjs --url 'http://localhost:4321/?winter=2027-01-01'`.
Run `node scripts/build-fonts.mjs` when new copy needs additional Latin characters.

## Analytics

Register events in [SITE_EVENTS](src/data/telemetry.ts) and send them with `data-track` or `capture()`.
Replays mask inputs and elements marked `.ac-private` or `data-private`. Local telemetry is off by default.
To test it, set `localStorage.setItem("ac:telemetry", "dev")` and reload. Remove the key afterward and reload.
