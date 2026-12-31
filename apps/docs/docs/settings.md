---
title: "Settings"
description: "A tour of Ardia's Settings window, pane by pane."
date: "2026-12-01"
---

Everything you can change in Ardia lives in one Settings window. Here's what's in each pane.

## Open Settings

:::tabs
::tab[Mac]
Press <kbd>⌘</kbd> <kbd>,</kbd> or choose **Ardia › Settings…** from the menu bar.

::tab[Linux and Windows]
Press <kbd>Ctrl</kbd> <kbd>,</kbd> or choose **Settings…** from Ardia's menu.
:::

The panes are listed down the left side. To jump straight to an option, type in the search field at the top of the sidebar. Search knows common names too, so "adblock" finds **Block ads** and "restore" finds **When Ardia quits**.

:::note{notitle}
Some rows only appear when they apply. For example, **Sidebar position** shows only with tabs in the sidebar, and **Sync folder** shows only once Sync is on. A few options are Mac only, such as **App Icon** and the web engine choice.
:::

## General

| Section | What you'll find |
|---|---|
| Search | Choose the default search engine, add site searches and shortcuts, and manage suggestions for all profiles. |
| Default browser | Make Ardia your default browser. |
| Startup and quitting | **Open Ardia at login**, **When Ardia quits** (what you see next time you open it: **Keep windows and tabs**, **Keep tabs unloaded** to keep every tab in the sidebar but open to a new tab, loading a tab only when you click it, or **Start fresh**), **Quitting with ⌘Q** (Ctrl+Shift+Q on Windows and Linux; see [Quitting](#quitting)) and **Ask before** (confirmations before closing a window, a tab group, and so on). |
| Web engine (Mac) | **Engine**: Automatic, Chromium or WebKit. See [Site controls](./site-controls.md) for when WebKit helps. |
| Downloads | **Downloads folder**, **Separate folder for each profile** and **Ask where to save each file**. |
| Content blocking | **Block ads**, **Block trackers**, **Block cookie banners** and **Filters and exceptions**. See [Site controls](./site-controls.md). |
| Sync | Turn on end-to-end encrypted sync and choose **What syncs**. See [Sync](./sync.md). |
| Updates | **Install updates automatically** (**Download updates automatically** on Linux), **Update channel** (Stable or Nightly) and **Version**. |
| Privacy | **Use secure DNS**, **Share anonymous crash reports and usage stats** and **What's sent**. See [Privacy](./privacy.md). |
| Import | **Import from another browser** (Chrome, Safari, Firefox and more; see [Move from another browser](./import.md)) and **Set up Ardia again**. |

### Quitting

**Quitting with ⌘Q** decides what happens when you press the quit shortcut:

- **Don't ask** quits right away. This is the default.
- **Show a dialog** asks first.
- **Press twice** shows a reminder for about two seconds and quits if you press the shortcut again while it shows. Holding the keys down doesn't count. A dialog asks instead when a window such as Settings is in front.

With **Show a dialog** or **Press twice**, quitting from a menu also asks with the dialog. If a file is still downloading, Ardia asks about that whichever you pick.

### Secure DNS

Under **General → Privacy**, turn on **Use secure DNS** and choose a provider. **Automatic** uses your current provider and can fall back to unencrypted DNS. Choosing a specific provider requires encrypted lookups for ordinary browsing, so sites may fail to load if that provider is unavailable.

For your own server, choose **Custom**, enter its DNS over HTTPS URL and select **Save**. Ardia checks the address format before saving. Use the full HTTPS address supplied by your provider.

On networks that require sign-in, Chromium can use unencrypted DNS to detect the sign-in page and open it in a separate window. Your chosen provider still applies to ordinary browsing.

This setting applies to Chromium tabs in all profiles and private windows on this computer. It doesn't sync. WebKit pages on Mac and Ardia's own requests continue to use system DNS. Device policies and parental controls can lock the setting.

## Profiles

Pick a profile at the top to edit it, and drag to reorder. <kbd>⌃</kbd> <kbd>1</kbd> to <kbd>⌃</kbd> <kbd>9</kbd> switch between profiles.

- **This profile**: **Colour** (the profile's theme), **Sync this profile**, **Preload pages** and **Site settings** (permissions, autoplay, notifications and zoom).
- **Passwords and autofill**: saved passwords (with import and export), addresses and cards. Showing a saved card number requires identity verification.
- **Extensions**: **Installed extensions** and **Get extensions** from the Chrome Web Store. Each profile has its own extensions.
- **Data**: **Export bookmarks** and **Clear browsing data**.
- **For all profiles**: **Default profile**, **Show the profile switcher in the sidebar**, **Switch profiles with the mouse's back and forward buttons**, **Share Top Apps** and **Use Ardia’s light or dark mode in every profile**.

## Tabs

- **Layout** controls tab placement, sidebar position, auto-hide and which buttons appear.
- **Media** includes Picture in Picture, playback and video settings.
- **Switching tabs** controls the tab switcher and which tab opens after you close one.
- **Tabs and Top Apps** controls unread badges, sleeping tabs, pinned tabs, Top Apps and the tab hover menu.
- **New tabs**: what **New tab opens** (the command bar or a New Tab page), a **Custom address**, where to **Add new tabs**, and **Share tabs across windows**.
- **Switching tabs**: choose the order you cycle through tabs, which profiles recent tabs come from, what the tab switcher shows and which tab becomes active after you close one.
- **Links**: Little Ardia for links from other apps, where links to other sites open, **Open pop-ups as tabs** and **Show Peek buttons**.
- **Clean up**: **Close unused tabs after**, **Suggest a clean-up** and **Tidy Tabs**.

## Appearance

Choose a theme, interface style, text size and page frame. Open **Toolbar** to change the address bar, show the full URL or shrink the toolbar while scrolling. See [Appearance](./appearance.md).

## Automations

- **Calendar** lets you connect a calendar for alerts and a countdown on supported systems. Grouping tabs for meetings works without calendar access.
- **Live folders**: connect GitHub, Bitbucket, Notion, Confluence or Google Drive, then right-click the sidebar and choose **New Live Folder**.
- **Link routing**: **Rules** that decide where links open, **Test a link**, where **Links no rule catches** go, and **Sites allowed to open apps** without asking.

## Plugins (Mac)

Official plugins, like **Command Line**, and plugins you add yourself. Plugins stay off until you turn them on, and each one asks first. See [Plugins](./plugins.md). Command Line's page also has **Show the control pill** and the programs you allowed to control Ardia.

## Shortcuts

- **Keyboard** lets you edit shortcuts, check conflicts and manage extension commands. **Reset all…** asks for confirmation and clears custom keyboard and mouse shortcuts across all filters.
- **Clicks**: which modifier opens a link in Peek or in split view, and whether <kbd>⌘</kbd>-clicking links creates tab groups.

## Advanced

- **Browsing**: **Zoom pages with ⌘-scroll** and **Chromium settings** (Chrome's own settings for fonts, languages and more).
- **Performance**: **Memory Saver**, **Sleep tabs unused for**, **Keep these sites awake**, **Warn about busy background tabs** and **Battery Saver**.
- **Web engine**, **Switching engines** and **WebKit pages** (Mac): choose where pages open, per-site engine rules, and how switching engines behaves.
- **Automation**: **Automation rules**, which keeps rules from `hooks.json` and `config.json` off until you approve them. Where the Command Line plugin isn't installed, **Let programs control Ardia** and **Show the control pill** are here too.
