# Kitchen Sink

A manifest 3 Ardia plugin that uses every Plugins v3 pillar at once, as a working reference.

- **GPUI panel and tab row**: a `dock.right` panel (`src/panel.tsx`) and a `sidebar.tabRow` wrap that keeps
  the stock row and adds a dot while the companion extension is connected.
- **Bundled Chrome extension**: `ext/` installs into every non-private profile and talks to the plugin over
  the authenticated loopback bridge (`globalThis.ardiaPluginBridge` with `send`, `request` and `on`).
- **Page script and style**: `scripts/inject.js` runs at `document_start` and `styles/page.css` lands before
  first paint on example.com. The panel's "Recolor page badge" button calls `ardia/scripts.updateStyle` live.
- **Live themes**: the `sink` theme recolors the accent, corners and glass, and the `github` theme takes over on
  github.com in dark mode. "Kitchen Sink: Toggle Theme" switches between the plugin theme and your own.
- **Streaming worker**: text typed in the panel streams back from `src/worker.ts` a few words at a time.

Turning the plugin off uninstalls only the extensions it installed, removes its scripts and styles from
Chromium and WebKit tabs, reverts every theme override and closes the bridge.

## Install

Copy this folder to `~/.config/ardia/plugins/kitchen-sink`, then turn it on in
Settings › Plugins › Plugin Access after reviewing what it asks for. Turn on UI Overrides for the themes and
the tab row.

## Test

```sh
node --test plugins/kitchen-sink/test/sink.test.ts
```
