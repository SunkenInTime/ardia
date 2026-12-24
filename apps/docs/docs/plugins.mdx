---
title: "Plugins"
description: "Add features to Ardia with plugins and Chrome extensions: install, turn on, update and remove them."
date: "2026-12-01"
category: "Extend"
categoryOrder: 5
categoryIcon: "puzzle"
order: 0
---
# Plugins

Plugins add features to Ardia itself, and Chrome extensions work as they do in Chrome.

A plugin is a folder with a `plugin.json` file. It can add commands to the command bar, buttons to the toolbar, items to tab menus, sidebar views, panels, address bar results, themes, settings rows, and commands for your terminal. Plugins load and unload without a restart, and nothing a plugin adds ever shows up in a private window.

<Callout type="note">
  Plugins run on macOS. On Linux and Windows, Settings › Plugins says they aren't available yet. Chrome extensions work on every platform.
</Callout>

## Official plugins

Official plugins are made by the Ardia team. They are listed at the top of **Settings › Plugins**, under **Official**.

Today there is one: **Command Line**, which puts the `ardia` command on your PATH so you can drive Ardia from the terminal. See [Command line](/cli).

<Steps>
  <Step title="Open Settings › Plugins">
    Find the plugin under **Official**.
  </Step>
  <Step title="Click Install…">
    Ardia downloads the plugin and checks it against the copy this version of Ardia was released with.
  </Step>
  <Step title="Review and confirm">
    A sheet lists what the plugin gets. Nothing is installed until you confirm.
  </Step>
</Steps>

You can also install official plugins during onboarding. The Command Line plugin starts ticked there, and **Skip** installs nothing.

If the download fails, the row says why (for example, "Check your internet connection") and offers **Try Again**.

### Updates

Official plugins update with Ardia. When a new version asks for nothing you hadn't already approved, it installs by itself, and the plugin's page says it updated and lists what's new. When it asks for more, the plugin keeps running as it is and its row offers **Update…**, which shows the consent sheet for the new version.

## Plugins you add

Your own plugins live in the `plugins` folder of your [config folder](/config), one folder per plugin:

```bash
~/.config/ardia/plugins/<name>/plugin.json
```

The folder name must match the plugin's `name`. Ardia watches the folder: a plugin appears, changes or disappears as soon as its files do. Because it's a plain folder, you can keep it in a dotfiles repo.

### Install a plugin

<Steps>
  <Step title="Add the folder">
    In **Settings › Plugins**, click **Show in Finder** and put the plugin's folder there. Or, with the `ardia` command installed, run:

    ```bash
    ardia plugins install ./my-plugin
    ```

    The command checks the manifest first. Add `--force` to replace a plugin that's already there.

    On Linux this needs a Command Line newer than 0.12.1. [Older versions use another folder](/config#the-config-folder), so put the plugin's folder there yourself.
  </Step>
  <Step title="Turn it on">
    A plugin you add arrives off. Open its page in Settings › Plugins and turn it on.
  </Step>
  <Step title="Approve what it gets">
    The consent sheet lists everything the plugin asks for: which tabs and pages it can read, which hosts it can reach, the commands it adds, and so on. Confirm to turn it on.
  </Step>
</Steps>

<Callout type="warning">
  If a plugin's `plugin.json` changes after you approved it, Ardia turns it off and its page says "Its plugin.json changed. Review it to turn it back on." Review the new sheet before you approve it again.
</Callout>

### A plugin's page

Click a plugin in Settings › Plugins to open its page. It shows:

- **What it gets**: the permissions you approved.
- **Settings**: any rows the plugin adds, such as an API token. Secret values are kept in your Keychain, never in a file.
- Its status (for example "Ready (on demand)" or "Running"), with **Show Log** and **Restart** when it runs code.
- **Problems**, if its manifest has any. A plugin with problems doesn't load.

### Turn off or remove a plugin

- **Turn it off** with the switch on its page. Everything it added goes away at once, and settings it changed go back.
- **Remove it** with **Remove…** on its page. For an official plugin, this removes its download and its commands on your PATH, and keeps its data, so installing it again picks up where you left off.

From the terminal:

```bash
ardia plugins list
ardia plugins disable my-plugin
ardia plugins remove my-plugin
```

## Chrome extensions

Ardia runs Chrome extensions from the Chrome Web Store. Each profile has its own extensions.

<Steps>
  <Step title="Open Settings › Profiles">
    Pick a profile and find its **Extensions** section.
  </Step>
  <Step title="Add an extension">
    Click **Open Web Store** and install as you would in Chrome. You can also use **Add from a Link…** (paste a Chrome Web Store link or an extension ID), **Load Unpacked Extension…** for a folder you're developing, or drop a `.crx` file on an Ardia window.
  </Step>
</Steps>

Click an extension in the list for its details:

- **Site access**: On all sites, On specific sites, or On click.
- **Pin to toolbar**: shows its button next to the address.
- **Allow in Incognito**.
- **Allow User Scripts**: lets userscript managers such as Tampermonkey run their scripts. Only turn it on for code you trust.
- **Extension options**, **View in Chrome Web Store** and **Remove Extension…**

Extensions update on their own, as in Chrome.

## Build your own

A plugin is a folder with a `plugin.json` manifest, plus any files it needs. A small one can be settings only; a bigger one adds JavaScript code (`main`) that renders native views.

```json
{
  "manifest": 2,
  "name": "example",
  "title": "Example",
  "description": "One line on what it does.",
  "version": "1.0.0",
  "icon": "sparkles",
  "main": "dist/index.js",
  "permissions": { "tabs": "read", "network": ["api.github.com"] },
  "contributes": {
    "commands": [{ "name": "releases", "title": "Show Releases", "view": "releases" }]
  }
}
```

- `name` is 1 to 40 lowercase letters, digits and dashes, and is also the folder name.
- `version` and `requires` (the oldest Ardia it runs on) are `MAJOR.MINOR.PATCH`.
- `icon` is an SF Symbol name.
- `permissions` says what the plugin may touch. Each permission shows on the consent sheet. `network` takes up to 32 host patterns, and the plugin's code can reach only those hosts.
- `contributes` lists what it adds: `commands`, `menus`, `toolbar`, `sidebarViews`, `panels`, `omnibox`, `themes`, `hooks`, `settings`, `tools` and `programs`.

Unknown keys are errors, so a typo never silently does nothing. To check a manifest from the terminal:

```bash
ardia plugins check ./my-plugin
```

<Callout type="info">
  A plugin's code runs in a separate, sandboxed process that is offline except for the hosts it lists. It never runs inside Ardia's own process.
</Callout>
