---
title: "The ardia command"
description: "Drive the Ardia you're running from the terminal: read and act on pages, organize tabs, react to events and reach every part of the browser."
date: "2026-12-01"
---

The `ardia` command drives the Ardia you're running from your terminal, shell scripts and other tools, with your own tabs and signed-in sites.

## What you can do with it

- **Read and use web pages** in your own browser, logged in as you: read a page's text, fill a form, click through a flow, take a screenshot, pull a table into JSON. See [Pages](./browse.md).
- **Organize your workspace**: open tabs in a group, pin, move, sleep, rename, build a whole layout in one call. See [Tabs, groups and windows](./tabs.md).
- **Run Ardia's own commands** (new tab, toggle sidebar, select tab 3) from a script or a keyboard tool.
- **Read your browser data**: history, pinned tabs, bookmarks, downloads and per-site notes. See [History, bookmarks and notes](./data.md).
- **Reach anything else** in the browser with `ardia call`: settings, profiles, splits, extensions, sync and more. See [ardia call](./call.md).
- **React to the browser**: run a program when a page loads, a tab goes idle or the Mac wakes. See [Events and hooks](./events.md).
- **Set Ardia up from files**: `config.json`, themes, userscripts and plugins. See [Config and themes](../config.md).

## Install it

On macOS, Linux and Windows the command comes with the official **Command Line** plugin.

:::steps
### Open Settings › Plugins [!toc]

Find **Command Line** under **Official**. Onboarding offers it too.

### Click Install… and confirm [!toc]

Ardia downloads the plugin, checks it against the copy this version of Ardia was released with, and turns it on. Its page in Settings › Plugins lists what it gets.

### Check that its switch is on [!toc]

Command Line's switch in Settings › Plugins should read on. In safe mode Ardia installs the plugin but leaves it off, and the switch can't turn it on until safe mode ends: click **Open Plugin Inspector** in Settings › Plugins, choose **Exit Safe Mode**, then turn Command Line on before you go on.

### Open a new terminal window and check [!toc]

```bash
ardia --version
ardia skills status
```
:::

On macOS and Linux, Ardia links the command at `~/.local/bin/ardia`. On Windows it puts `ardia.exe` in `%LOCALAPPDATA%\Ardia\bin` and adds that folder to your account's PATH. Command Line's page in **Settings › Plugins** shows whether it's on your PATH, or why not, with **Try Again**.

The command updates with Ardia: when a new Ardia brings a new version and it asks for nothing new, it installs by itself. To remove it, open Command Line in Settings › Plugins and click **Remove…**.

:::note{notitle}
If your shell says `ardia: command not found`, `~/.local/bin` isn't on your PATH yet. Open a new terminal window, or add `export PATH="$HOME/.local/bin:$PATH"` to your shell's startup file.
:::

### On Windows

If **Command Line** isn't listed under **Official**, update Ardia: your version came out before the Windows build of the command.

Programs that were open during the install keep the old PATH. Open a new terminal, and restart your editor or agent app, before you run `ardia`. Then check it in PowerShell:

```powershell
Get-Command ardia
ardia --version
ardia tabs
```

If PowerShell can't find `ardia` in a new terminal, check that the command is there and look at Command Line's page in **Settings › Plugins**, which says why it isn't linked:

```powershell
& "$env:LOCALAPPDATA\Ardia\bin\ardia.exe" --version
```

- **`ardia.exe` isn't signed yet**, like the rest of Ardia for Windows. Ardia checks the download against the copy it was released with, but Smart App Control or your organization's policy can still block it. See [Windows blocked Ardia](../windows-blocked.md).
- **`ardia computer` isn't available on Windows.** It drives native apps on macOS and Linux.
- **Scripts have no system sandbox on Windows.** `ardia browse script` and `ardia repl` run with your account's permissions, so only run scripts you trust.
- The examples here use a Unix shell. PowerShell has no `<<'EOF'`: save the script to a file and run `ardia browse script --close -f task.js`.

## Set up a coding agent

During onboarding, choose **Set up agents** with Command Line selected, or install Command Line later in Settings. Review the permissions before approving. Ardia looks for Claude Code, Codex, Cursor, OpenCode, T3 Code, Hermes, OpenClaw, Herdr and Orca and installs the skill for each one it finds, skipping custom folders and skills you removed. If none are present it uses `~/.agents/skills/ardia`.

Once the command is linked, choose **Copy Prompt** on its Settings page and paste it into a new agent session:

> Use Ardia to read the title of example.com in a temporary tab, then close it.

Expect **Example Domain**. To try the same read-only task from a terminal with Command Line 0.12.3:

```bash
ardia browse script --close -e "return await withTab('https://example.com', p => p.title())"
```

If the command reports an unknown flag, check `ardia --version` and update Ardia to get the latest Command Line plugin.

If your agent doesn't see the skill, run `ardia skills status`. After adding an agent, run `ardia skills install --auto` and restart its session. See [multi-step scripts](./browse.md#multi-step-tasks) for a comparison across pages.

To give an agent browser tools through the Model Context Protocol instead, see [Connect an MCP client](./mcp.md).

## The control switch

The command reaches Ardia while control is on. Where Command Line is installed, control is its switch in **Settings › Plugins**. Where Command Line isn't offered, or a profile had control on before Command Line was installed, the switch is **Settings › Advanced › Let programs control Ardia**. Ardia's control socket checks that switch, not whether the plugin is installed. With it off, commands that talk to Ardia exit with code `2` and say that Ardia can't be reached. Commands that only work on files (`ardia config`, `ardia theme`, `ardia plugins check`) work either way.

:::warning{notitle}
While control is on, any program you run can fully control Ardia: every tab and page, your signed-in sites and their cookies, and uploads and downloads of any file on your computer. Turn it off when you don't need it.
:::

An Off you chose stays off across restarts, and updating the plugin doesn't turn it back on. The control pill's **Stop** turns the switch off too. A program that isn't part of Ardia still asks before it can control Ardia, and the ones you allowed are listed on Command Line's page in **Settings › Plugins**.

### The control pill

While a program drives Ardia, a small pill at the bottom of the page shows its icon and a **Stop** button. Point at the icon to see which program it is.

- **Stop** turns control off at once. Whatever the command was doing ends, and it reports the outcome as unknown.
- Point at the pill and a close button slides out next to **Stop**. It hides the pill without stopping control.
- **Show the control pill** on Command Line's page in **Settings › Plugins** turns the pill off for good. Where Command Line isn't installed, the same switch is in **Settings › Advanced**.

Reading commands like `ardia tabs`, `ardia windows` and `ardia events` don't show the pill, so a hook runner connected all day doesn't keep it up.

### Other programs (macOS)

The bundled `ardia` gets in at once. Any other program that connects to Ardia's control socket has to ask first: Ardia shows "A program wants to control Ardia" with the program's name, who signed it and its path. You choose **Allow Once**, **Allow for 30 Minutes**, **Always Allow** or **Don't Allow**. A program that runs or forwards what it is given (a shell, an interpreter such as `python3` or `node`, a debugger or emulator, or a relay such as `nc`, `socat` or `ssh`) only gets **Allow Once**, because anything it runs or forwards would get in under the same approval. The programs you allowed are listed on Command Line's page in **Settings › Plugins**, where removing one also closes its open connections.

## First commands

```bash
ardia --help-all                   # every command
ardia tabs                         # your windows, spaces, pinned tabs and groups
ardia windows                      # windows and their tabs
ardia commands                     # Ardia commands you can run
ardia run newTab                   # run one
ardia browse open example.com --read   # read a page in a background tab
ardia history --days 1             # what you visited today
ardia methods                      # everything ardia call can reach
```

Use `ardia <command> --help` for command options and `ardia browse <command> --help` for page commands. For script examples, run `ardia guide script`.

## How it reaches the browser

The command talks to the Ardia that's running on your computer. It never starts a browser of its own, so it always works with your real tabs, profiles and logins.

- **The control socket** carries most commands (`tabs`, `run`, `call`, `events`, `history` and the rest). It's a private socket in Ardia's data folder that only your user account can open, and it exists only while control is on.
- **Pages** (`ardia browse`) are driven through the browser's DevTools connection, the same one Chrome's developer tools use, so the command can read, click and type in any tab.
- **`ardia browse` works in background tabs of its own.** It never takes over the tab you're looking at unless you ask it to (`ardia browse here` or `ardia browse tab active`), and `ardia browse close` closes only the tabs it opened.
- **Private windows are never reachable.** They don't appear in lists, don't send events and can't be driven.

By default the command finds the installed Ardia. `--data-dir DIR` (or `$ARDIA_DATA_DIR`) points it at another Ardia data folder. If Ardia has only just started, the command waits for it, for up to about 15 seconds.

## Next

:::cards{cols=2}
::card[Pages](./browse.md){icon=globe}
Read pages, click, fill forms, take screenshots, wait, batch and script with `ardia browse`.
::card[Tabs, groups and windows](./tabs.md){icon=panel-left}
List and organize tabs and groups, run Ardia commands, apply whole layouts.
::card[History, bookmarks and notes](./data.md){icon=history}
Read history, pinned tabs, bookmarks and downloads, and keep notes per site.
::card[ardia call](./call.md){icon=plug}
Discover and call any method Ardia offers, with parameters as JSON.
::card[Events and hooks](./events.md){icon=zap}
Stream events, run a program for each one, keep hooks running at login.
::card[Scripting](./scripting.md){icon=file-code}
JSON output, exit codes, options, environment variables and full recipes.
::card[Connect an MCP client](./mcp.md){icon=plug}
Give Claude Code, Codex, Cursor, T3 Code and other MCP clients tools for your browser.
::card[Reference](./reference.md){icon=book}
Every command and subcommand, with its usage line and every flag.
::card[Config and themes](../config.md){icon=settings}
`ardia config`, `ardia theme`, userscripts and hooks.json.
:::
