---
title: "Automation"
description: "Control Ardia from AppleScript, Raycast, other apps' links and your own programs."
date: "2026-12-01"
category: "Extend"
categoryOrder: 5
categoryIcon: "puzzle"
order: 2
---
# Automation

Ardia can be scripted from AppleScript, Raycast and your own programs, and it can react to what happens in the browser.

## AppleScript

Ardia has an AppleScript dictionary. Open it in Script Editor with **File › Open Dictionary…** and pick Ardia. It covers:

- **windows**: `id`, `name`, `URL`, `active tab`, `active tab index` (settable), `active profile`, `incognito`, `minimized`, `zoomed`, and their tabs.
- **tabs**: `id`, `title`, `URL` (settable, which loads the address), `loading`, `isPinned`, `isFocused`.
- **profiles**: `id`, `name`, `index`, and their tabs.
- **commands**: `make`, `close`, `reload`, `go back`, `go forward`, `focus` (a tab, or a profile in the front window) and `execute` (run JavaScript in a tab).

```applescript
tell application "Ardia"
  make new window with properties {URL:"https://example.com"}
  make new tab with properties {URL:"https://ardia.dev"}
  set URL of active tab of front window to "https://example.com"
  get title of every tab of front window
  reload active tab of front window
  focus (tab 2 of front window)
end tell
```

The first time a script or app controls Ardia, macOS asks whether to allow it. You can change that later in **System Settings › Privacy & Security › Automation**.

<Callout type="note">
  `execute` is off by default, as in Chrome. To let scripts run JavaScript in pages, check **View › Developer › Allow JavaScript from Apple Events**. Until then, `execute` fails with an error saying it's turned off.
</Callout>

## Raycast

The Ardia extension for Raycast lists your tabs and profiles and switches to them. It talks to Ardia through AppleScript, so Ardia has to be running.

| Command | What it does |
| --- | --- |
| **Search Tabs** | Every window's tabs, in sidebar order. <kbd>↵</kbd> switches to a tab, <kbd>⇧⌘C</kbd> copies its URL, <kbd>⌃X</kbd> closes it. |
| **Search Profiles** | Your profiles, with how many tabs each has open. <kbd>↵</kbd> shows one in the front window, <kbd>⌘↵</kbd> in a new window. |
| **New Tab** | Opens a tab with a URL or a search, read the way the command bar reads it. |
| **New Window** | Opens a window in your default profile, or the profile you name. |
| **New Incognito Window** | Opens an incognito window. |

The extension's source is in the Ardia repository, under `integrations/raycast`. To install it from there, you need Raycast and Node 22 or newer:

```bash
cd integrations/raycast
npm install
npm run dev
```

The extension stays in Raycast after you stop `npm run dev`. The first time it runs, allow Raycast to control Ardia when macOS asks.

## Links from other apps

When Ardia is your default browser, it opens `http`, `https` and `file` links from other apps. **Settings › Automations › Link routing** decides where they go: add rules that send links from an app, or links to a site, to a profile, as a new tab, a new window or in Little Ardia, and pick what happens to links no rule catches.

Inside Ardia, `ardia://` addresses open Ardia's own pages, for example `ardia://history`, `ardia://bookmarks`, `ardia://downloads` and `ardia://settings`. Ardia doesn't register an `ardia://` scheme with macOS, so other apps can't open these addresses.

## Programs and scripts

For anything beyond AppleScript, use the [`ardia` command](/cli). It works while control is on: the **Command Line** plugin's switch in **Settings › Plugins**, or **Settings › Advanced › Let programs control Ardia** where Command Line isn't installed. See [The control switch](/cli#the-control-switch).

```bash
ardia run newTab                  # run one of Ardia's commands
ardia tabs --json                 # read the workspace
ardia call windows --json         # call any method (ardia methods lists them)
```

### React to events

`ardia events` prints what happens in the browser as it happens, and `ardia on` runs a program for each event:

```bash
ardia events tab.navigated tab.opened
ardia on tab.navigated --match 'https://*.youtube.com/*' -- ~/bin/yt-hook
```

Events include `window.opened`, `window.focused`, `tab.opened`, `tab.closed`, `tab.activated`, `tab.navigated`, `tab.moved`, `tab.crashed`, `media.started`, `media.stopped`, `split.created`, `pin.added`, `profile.switched`, `app.launched` and more. Run `ardia events --help` for the full list.

The program gets the event's JSON on stdin, plus `ARDIA_EVENT`, `ARDIA_URL`, `ARDIA_TITLE`, `ARDIA_TAB_ID`, `ARDIA_WINDOW_ID` and `ARDIA_PROFILE` in its environment. URLs arrive without their query and fragment unless you add `--full-urls`. Private windows never send events.

To keep a reaction running all the time, write it as a hook in `hooks.json`. See [Hooks](/config#hooks).

### The control socket

Under the hood, the `ardia` command talks to Ardia over a Unix socket, `ArdiaControl.sock`, in Ardia's data folder. It exists only while control is on, and only your user account can connect. Each line is one JSON message:

```json
{"id": 1, "method": "run", "params": {"command": "newTab"}}
```

Ardia answers with `{"id": 1, "result": …}` or `{"id": 1, "error": {"code": "…", "message": "…"}}`.

On macOS, a program that isn't the bundled `ardia` must be allowed first: Ardia asks "A program wants to control Ardia" and you choose **Allow Once**, **Allow for 30 Minutes**, **Always Allow** or **Don't Allow**. A program that runs or forwards what it is given (a shell, an interpreter such as `python3` or `node`, a debugger or emulator, or a relay such as `nc`, `socat` or `ssh`) only gets **Allow Once**, because anything it runs or forwards would get in under the same approval. Manage them on Command Line's page in **Settings › Plugins**.

<Callout type="info">
  Most scripts don't need the socket directly. `ardia call <method> --json` sends any method and prints the answer, and `ardia methods` lists what your version of Ardia offers.
</Callout>
