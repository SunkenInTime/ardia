# Zen Tiling Shell

A manifest 3 Ardia plugin that replaces the whole window (`window.root`) with a tiling browser shell.

- Two to four live tabs side by side, each in its own `<TabViewport />` pane with a focus ring.
- The stock sidebar (tabs, address bar and Spaces) stays on the left through `<NativeSlot name="sidebar.root" />`.
- Split adds the next tab in the window as a pane, or opens a new tab when every tab is already shown.
- Selecting a tab in the sidebar shows it in the focused pane; focusing a pane activates its tab, so
  page shortcuts act on the pane you see.
- Every browser window keeps its own panes and only shows its own tabs.
- Closing a tab removes its pane, and the shell never drops below one pane.
- Safe Mode (Cmd+Option+Shift+R, or Ctrl+Alt+Shift+R) brings back the stock window at once; turning the
  plugin off restores it with no slots, viewports or shortcuts left behind.

## Commands

| Command | Keys |
| --- | --- |
| Zen: Split Pane | Cmd/Ctrl+Alt+\ |
| Zen: Close Pane | Cmd/Ctrl+Alt+W |
| Zen: Focus Next Pane | Cmd/Ctrl+Alt+] |
| Zen: Focus Previous Pane | Cmd/Ctrl+Alt+[ |

## Install

Copy this folder to `~/.config/ardia/plugins/zen-tiling-shell`, then turn it on in
Settings › Plugins › Plugin Access after reviewing what it asks for. Turn on Replace the Whole Window and
Show Tabs in Its Panels so the shell can take over the window and show live tabs.

## Test

```sh
node --test plugins/zen-tiling-shell/test/tiling.test.ts
```
