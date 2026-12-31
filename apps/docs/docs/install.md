---
title: "Install and update"
description: "Download Ardia for Mac, Linux or Windows, and choose how it updates."
date: "2026-12-13"
---

Download Ardia from [ardia.dev](https://ardia.dev/downloads/), install it, and choose whether you get updates from the Stable or Nightly channel.

## Install Ardia

:::tabs
::tab[macOS]{icon=apple}
**You need:** a Mac with Apple Silicon (M1 or later) running macOS 14 Sonoma or later.

:::steps
### Download [!toc]

Get the DMG from [ardia.dev/downloads](https://ardia.dev/downloads/).

### Install [!toc]

Open the DMG and drag Ardia into your Applications folder.

### Open Ardia [!toc]

Start Ardia from Applications. Setup walks you through your layout, look and search engine, and offers to import from your old browser.
:::

Prefer Homebrew? Run:

```bash
brew install ardia-browser/tap/ardia
```

For the Nightly build, use `brew install ardia-browser/tap/ardia@nightly` instead.

Ardia is signed and notarized by Apple.

::tab[Linux]{icon=terminal}
Ardia runs on Wayland or X11. Check that your release has a package for your CPU.

On **[Arch Linux and Omarchy](./linux.md#arch-linux)** (x86-64), we recommend Ardia's signed pacman repository. Choose Stable or Nightly and get `ardia-bin` with your system updates.

For [Arch Linux ARM](./linux.md#manual-arch-installs), use the manual package instead.

- [Debian and Ubuntu](./linux.md#debian-and-ubuntu)
- [Fedora and openSUSE](./linux.md#fedora-and-opensuse)
- [Flatpak](./linux.md#flatpak)
- [AppImage and tarball](./linux.md#appimage-and-tarball)

::tab[Windows]{icon=monitor}
**You need:** Windows 10 or 11, on x64 or Arm64.

:::steps
### Download [!toc]

Get `Ardia-Setup-x64.exe` or `Ardia-Setup-arm64.exe` from [ardia.dev/downloads](https://ardia.dev/downloads/).

### Run the installer [!toc]

The installer is per user, so it doesn't need an administrator. The installer isn't signed yet, so SmartScreen asks first: choose **More info**, then **Run anyway**. If Windows blocks it without that choice, see [Windows blocked Ardia](./windows-blocked.md). For error 577, install the latest version once more first; if it comes back, a policy blocked it.
:::

:::note{notitle}
Ardia for Windows is an early (alpha) build. Expect rough edges.
:::
:::

## Updates

:::tabs
::tab[macOS]{icon=apple}
Ardia checks for updates on its own. To check now, choose **Ardia › Check for Updates…**.

In **Settings › General › Updates** you can:

- Turn **Install updates automatically** on or off. With it on, updates install the next time Ardia restarts.
- See your version and check for updates.

After an update, Ardia opens the release notes in a new tab. You can find them again in **Help › Release Notes**.

::tab[Linux]{icon=terminal}
- **`.deb`, tarball and AppImage:** Ardia updates itself. With **Settings › General › Updates › Download updates automatically** on, updates download in the background, and the **Update** button installs them (asking for your password on a `.deb` or tarball) and restarts Ardia.
- **Arch and Omarchy** get updates through [pacman](./linux.md#arch-linux) once you add the repository.
- **[RPM](./linux.md#fedora-and-opensuse) and [Flatpak](./linux.md#flatpak)** users get a notification when a new release is out. Follow the instructions for your package.

::tab[Windows]{icon=monitor}
Ardia updates itself.
:::

## Stable or Nightly

Ardia has two update channels. Pick one in **Settings › General › Updates › Update channel**. On Arch and Omarchy, this setting controls notifications. Choose the [pacman repository](./linux.md#choose-a-channel) to change which builds you install.

| Channel | What you get |
|---|---|
| **Stable** | Fully tested releases. The right choice for most people. |
| **Nightly** | Fixes and new features first, with less testing. Nightly users get Stable releases too. |

On Windows, every build is a Nightly for now.

:::warning{notitle}
To go back from Nightly to Stable, wait until Stable catches up. An older Chromium can't open profiles a newer one has used.

With pacman, replace the Nightly section with the Stable section and update your system. For self-updating installs, quit Ardia and install the latest stable release from ardia.dev. Then set **Update channel** back to **Stable**.
:::

## Make Ardia your default browser

Open **Settings › General › Default browser** and choose to make Ardia your default. You can also do this during setup.
