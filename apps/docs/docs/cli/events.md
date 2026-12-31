---
title: "Events and hooks"
description: "Watch what happens in Ardia with ardia events, run a program for each event with ardia on, and keep hooks running with ardia hooks."
date: "2026-12-01"
---

Ardia reports what happens in the browser as events, and the `ardia` command can print them, run a program for each one, or keep a set of hooks running all the time.

Hooks run outside Ardia as ordinary programs, so nothing you write runs inside the browser.

## Events

| Event | When |
| --- | --- |
| `window.opened`, `window.closed`, `window.focused` | A window opens, closes or takes focus |
| `tab.opened`, `tab.closed`, `tab.activated` | A tab opens, closes or is shown |
| `tab.navigated` | A tab goes to a new page |
| `tab.moved` | A tab moves |
| `tab.crashed` | A tab's page crashes |
| `tab.idle`, `tab.resumed` | A tab goes unused for the `--idle` time, then is used again |
| `media.started`, `media.stopped` | A tab starts or stops playing |
| `page.error` | A page error |
| `peek.opened`, `peek.closed` | Peek opens or closes |
| `littleArdia.opened` | Little Ardia opens |
| `split.created`, `split.closed` | A split view is made or ended |
| `pin.added`, `pin.removed` | A tab is pinned or unpinned |
| `profile.switched` | A window switches profile |
| `settings.changed` | A setting changes |
| `app.launched`, `app.quitting` | Ardia starts or quits |
| `app.activated`, `app.deactivated` | Ardia comes to the front or goes to the back |
| `notification.shown` | A site shows a notification |
| `system.sleep`, `system.wake` | The computer sleeps or wakes |
| `user.idle`, `user.active` | You stop using the computer for the `--idle` time, then come back |

`notification.shown`, `app.activated`, `app.deactivated`, `system.sleep`, `system.wake`, `user.idle` and `user.active` come only when you name them, never by default. `tab.idle`, `tab.resumed`, `user.idle` and `user.active` need `--idle`.

Private windows never send events.

## Watch events

```bash
ardia events                              # every default event, until you press Ctrl-C
ardia events tab.navigated tab.opened     # only these
ardia events --json                       # the raw JSON line of each event
ardia events --full-urls tab.navigated    # keep each URL's query and fragment
ardia events tab.idle --idle 30m          # tabs unused for 30 minutes
ardia events system.wake user.active --idle 10m
```

Each JSON line looks like `{"event": "tab.opened", "time": 1730400000000, "data": {…}}`. URLs come without their query and fragment unless you pass `--full-urls`, because they can hold search terms and tokens.

An unknown event name fails with the closest names and exit code `1`. A lost connection exits `2`, and Ctrl-C exits `130`.

## Run a program for each event

```bash
ardia on EVENT[,EVENT...] [--match PATTERN]... [--timeout S] [--idle DURATION] [--full-urls] -- PROGRAM [ARGS...]
```

```bash
ardia on tab.navigated --match 'https://*.youtube.com/*' -- ~/bin/yt-hook
ardia on tab.opened,tab.closed -- /bin/sh -c 'echo "$ARDIA_EVENT $ARDIA_URL" >> ~/tabs.log'
ardia on tab.idle --idle 30m -- ~/bin/park-tab
```

The program gets the event's JSON line on **stdin**, and these **environment variables**:

| Variable | Value |
| --- | --- |
| `ARDIA_EVENT` | The event name |
| `ARDIA_URL` | The tab's URL |
| `ARDIA_TITLE` | The page title |
| `ARDIA_TAB_ID` | The tab's id |
| `ARDIA_WINDOW_ID` | The window's id |
| `ARDIA_PROFILE` | The profile |

They're set or removed for every run, never left over from an earlier one, and never carry a notification's text.

- `--match` takes URL match patterns like `https://*.example.com/*`. Repeat it for several; any one may match. Events without a URL never match.
- The program runs directly, not through a shell, unless the program is a shell. A leading `~` is expanded.
- One run at a time. At most 100 events wait; past that the oldest are dropped with a warning.
- `--timeout 90s` stops a run after that long (default `60s`; a plain number is seconds): first `SIGTERM`, then `SIGKILL` 5 seconds later.
- When Ardia quits or control turns off, `ardia on` waits and reconnects.

:::warning{notitle}
URLs and titles come from web pages. Treat them as untrusted text: never paste them into a shell command line, and escape control characters before you print them to a terminal.
:::

### A first hook program

```bash
#!/bin/sh
# ~/bin/yt-hook: log every YouTube video you open
printf '%s\t%s\n' "$(date '+%F %T')" "$ARDIA_URL" >> "$HOME/youtube.log"
```

```bash
chmod +x ~/bin/yt-hook
ardia on tab.navigated --match 'https://*.youtube.com/*' --full-urls -- ~/bin/yt-hook
```

## Keep hooks running: hooks.json

`ardia on` runs until you stop it. To keep hooks running all the time, put them in `hooks.json` in your [config folder](../config.md) and let `ardia hooks` run them:

```json
{
  "hooks": [
    { "name": "yt-log", "on": "tab.navigated", "match": "https://*.youtube.com/*", "run": ["~/bin/yt-hook"], "fullUrls": true },
    { "name": "fresh-tab", "on": "app.launched", "command": "newTab" },
    { "name": "park", "on": "tab.idle", "idle": "2h", "command": "togglePin" },
    { "name": "standup", "at": "09:55", "days": ["mon", "tue", "wed", "thu", "fri"], "run": ["~/bin/standup"] },
    { "name": "sync", "every": "1h", "run": ["~/bin/sync"] }
  ]
}
```

A hook has one trigger (`on`, `at`, `every` or `omnibox`) and one action (`run`, `command`, or an answer such as `rewrite` or `cancel`). The full file format, including rules that rewrite, cancel or route links before Ardia opens them, is in [Hooks](../config.md#hooks).

```bash
ardia hooks list               # check hooks.json and list each hook, and whether it runs at login
ardia hooks run                # run them in this terminal until Ctrl-C
ardia hooks run --log -        # with output in the terminal instead of the log file
ardia hooks install            # run them at every login
ardia hooks uninstall          # stop running them at login
```

- `hooks run` re-reads `hooks.json` when it changes. An invalid file keeps the hooks that were loaded before, and logs why.
- `hooks list --json` prints the hooks as JSON, and exits `1` when `hooks.json` is invalid.
- `hooks install` and `uninstall` are refused with `--data-dir` or `$ARDIA_DATA_DIR` set, so a test setup never touches your login items.

:::tabs
::tab[macOS]
`ardia hooks install` writes the LaunchAgent `~/Library/LaunchAgents/dev.ardia.hooks.plist`, which runs `ardia hooks run` at login and keeps it alive. Output goes to `~/Library/Logs/Ardia/hooks.log`, rotated at 5 MB.

::tab[Linux]
`ardia hooks install` writes the systemd user service `dev.ardia.hooks.service` in `~/.config/systemd/user` and enables it. Output goes to `~/.local/state/ardia/hooks.log`.
:::

### Scheduled hooks

`at` runs a hook at a time of day (`"09:55"`, with optional `days` from `mon` to `sun` and a `timezone`), and `every` runs it on an interval (`"30m"`, `"1h"`, at least `1m`). A scheduled hook's program gets a `schedule.fired` event.

Runs missed while the computer slept aren't replayed one by one: the first check afterwards runs the hook once and moves on. If a hook's previous run is still going, that firing is skipped.

### Approvals

Hooks that could send your browsing somewhere stay off until you approve them in **Settings › Advanced › Automation rules**: rewrites to another site, link routing, download folders outside `~/Downloads`, programs that decide what Ardia does, and address bar providers. Editing an approved hook needs a new approval. See [Hooks](../config.md#hooks).
