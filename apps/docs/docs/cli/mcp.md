---
title: "Connect an MCP client"
description: "Connect Claude Code, Codex, Cursor, T3 Code or another MCP client to the Ardia you're running, on macOS, Linux and Windows."
date: "2026-12-31"
---

`ardia mcp` is a Model Context Protocol server. It gives an MCP client tools to read and act on pages in the Ardia you're running, with your signed-in sites.

## Before you start

1. [Install Command Line](./index.md#install-it) in **Settings › Plugins** and leave its switch on.
2. Keep Ardia open. The server connects to it and doesn't start a browser.
3. On macOS and Linux, restart the client if it was open during the install, so it finds `ardia` on your PATH.

The client starts the server itself and talks to it over standard input and output. There's no port or address to enter.

## Claude Code, Codex and Cursor

```bash
ardia mcp install
ardia mcp status
```

`install` adds Ardia to the clients it finds and keeps your other servers. It finds Claude Code by its config file, and Codex and Cursor by their config file or settings folder, where it creates the file if it's missing. Use `--client claude`, `--client codex` or `--client cursor` for one of them, and `--dry-run` to see the change first. `ardia mcp uninstall` removes only Ardia's entry.

:::warning{notitle}
**On Windows, run `ardia mcp install` again if you ran it with Command Line 0.12.2.** That version saved just `ardia`, and a client can then run an `ardia.exe` from the project folder you opened instead of Ardia's. Newer versions save the full path. `ardia mcp status` marks the entries to fix with ✗.
:::

## T3 Code

:::steps
### Open Settings › Tools [!toc]

Under **MCP servers**, click **Add server**.

### Choose Command and fill it in [!toc]

Set **Name** to `ardia`. Set **Command** to `ardia`, or on Windows to the full path of `ardia.exe`. Then add one argument: `mcp`.

To get the full path on Windows, run this in PowerShell:

```powershell
(Get-Command ardia.exe).Source
```

### Click Add server [!toc]

Start a new thread, so its agent gets the tools.
:::

## Other clients

Add a server that runs a local command (often called **stdio**), with `mcp` as its only argument. Many clients take JSON. On macOS and Linux:

```json
{
  "mcpServers": {
    "ardia": {
      "command": "ardia",
      "args": ["mcp"]
    }
  }
}
```

On Windows, always use the full path, so the client can't run an `ardia.exe` from the project folder instead. `(Get-Command ardia.exe).Source` prints it in PowerShell. Double each backslash:

```json
{
  "mcpServers": {
    "ardia": {
      "command": "C:\\Users\\you\\AppData\\Local\\Ardia\\bin\\ardia.exe",
      "args": ["mcp"]
    }
  }
}
```

If a client on macOS or Linux can't find `ardia`, give it the full path too. `command -v ardia` prints it.

## Check that it works

Ask the client:

> Use Ardia to read the title of example.com in a temporary tab, then close it.

Expect **Example Domain**. If the tools are there but every call fails, run `ardia tabs`. Exit code `2` means Ardia isn't running or [control is off](./index.md#the-control-switch).

:::warning{notitle}
A connected client can use every site you're signed in to. On Windows, scripts it runs through Ardia also have your account's permissions, with no system sandbox. Only connect clients you trust.
:::
