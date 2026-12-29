---
title: "Install on Linux"
description: "Install and update Ardia on Arch Linux, Omarchy, Debian, Ubuntu, Fedora, openSUSE, NixOS and other Linux distributions."
date: "2026-12-17"
category: "Getting Started"
categoryOrder: 0
categoryIcon: "rocket"
order: 3
---
# Install on Linux

Ardia runs on Wayland and X11. The examples below use x86-64 packages; on ARM64, swap `x64` for `arm64` in the file name. Choose one installation method.

## Arch Linux

On **x86-64** Arch and Omarchy, use Ardia's signed pacman repository to get `ardia-bin` with your system updates. You don't need an AUR helper.

The Ardia packages on the AUR are made by other people, and we don't test them. Our own repository is the one we build and check.

On **ARM64** (`aarch64`), skip repository setup and follow [Manual Arch installs](#manual-arch-installs). The repositories only serve `x86_64`.

**Already have Ardia?** Check who owns the browser and which repositories pacman uses.

```bash
pacman -Qo /usr/bin/ardia
pacman-conf --repo-list
```

- If `ardia-bin` owns the browser and you see `ardia` or `ardia-nightly`, skip to [Update Ardia](#update-ardia).
- If you installed `ardia-bin` with `makepkg -si` and neither repository is listed, you can add the repository below and keep your installed package.
- If no package owns an existing `/usr/bin/ardia`, stop here. The tarball's `install.sh` puts files in the same locations as the pacman package. Keep using its built-in updater and avoid forcing an overwrite.

### Verify the signing key

Download the [public key](https://ardia.dev/arch/ardia.asc) and display its fingerprint.

```bash
curl -fLSs https://ardia.dev/arch/ardia.asc -o ardia.asc
gpg --show-keys --fingerprint ardia.asc
```

Check that there is exactly one primary key (`pub`) and its full fingerprint matches the one below. You can also check it in [Ardia's source repository](https://github.com/ardia-browser/ardia/blob/main/scripts/build/linux/linux-port.md#installing-on-linux).

```text
A7B4 D285 1BB4 4561 DD10 C03B 4847 42F0 A39B 0332
```

Stop if either check fails. Once verified, trust the key system-wide for pacman.

```bash
sudo pacman-key --add ardia.asc
sudo pacman-key --lsign-key A7B4D2851BB44561DD10C03B484742F0A39B0332
```

### Choose a channel

Add **one** of these sections to the end of `/etc/pacman.conf`, after your distribution's repositories. Keep `$arch` exactly as shown.

**Stable** is recommended for most people.

```ini
[ardia]
SigLevel = Required TrustedOnly
Server = https://ardia.dev/arch/stable/$arch
```

**Nightly** gets new builds sooner and also receives newer stable releases.

```ini
[ardia-nightly]
SigLevel = Required TrustedOnly
Server = https://ardia.dev/arch/nightly/$arch
```

Pacman follows the repository you chose. Set **Settings › General › Updates › Update channel** in Ardia to match so you get the right notifications.

### Install Ardia

On **Arch Linux**, upgrade your system and install Ardia together.

```bash
sudo pacman -Syu --needed ardia-bin
```

On **Omarchy**, update through Omarchy first.

```bash
omarchy update
```

After the update finishes and you've completed any reboot, install Ardia.

```bash
sudo pacman -S --needed ardia-bin
```

Run `pacman -Si ardia-bin` and check that **Repository** shows the channel you selected.

### Update Ardia

Run `sudo pacman -Syu` on Arch Linux or `omarchy update` on Omarchy. Restart Ardia after the upgrade. If pacman doesn't offer the version in the notification, check that the repository matches your channel and that the package has been published.

Omarchy can replace `/etc/pacman.conf` when you change channel or region, or run `omarchy refresh pacman`. Check `pacman-conf --repo-list` afterward. If the Ardia repository is missing, [add its section again](#choose-a-channel). Omarchy's `pre-refresh-pacman` hook can also restore custom repositories.

### Uninstall Ardia

Run `sudo pacman -R ardia-bin` and remove the Ardia section from `/etc/pacman.conf`. If you no longer use either Ardia repository, remove the signing key.

```bash
sudo pacman-key --delete A7B4D2851BB44561DD10C03B484742F0A39B0332
```

### Manual Arch installs

For ARM64 or manual updates, download `ardia-bin-<version>.src.tar.gz` from [GitHub Releases](https://github.com/ardia-browser/ardia/releases). If the release offers a separate `ardia-bin-<version>-arm64.src.tar.gz`, choose that file on ARM64.

Unpack the archive and open the `ardia-bin` directory. Check that `PKGBUILD` lists your architecture in `arch`. With `base-devel` installed, run `makepkg -si` as your regular user. Repeat with each new release.

## Debian and Ubuntu

On Debian 13, Ubuntu 24.04 or later, download the `.deb` from [GitHub Releases](https://github.com/ardia-browser/ardia/releases). Use the downloaded filename in place of the example.

```bash
sudo apt install ./Ardia-<version>-linux-x64.deb
```

## Fedora and openSUSE

For Stable, add Ardia's signed RPM repository. On Fedora with DNF 5, run

```bash
sudo dnf config-manager addrepo --from-repofile=https://ardia.dev/rpm/ardia.repo
sudo dnf install ardia
```

On RHEL 9 and related distributions with DNF 4 and `dnf-plugins-core`, run

```bash
sudo dnf config-manager --add-repo https://ardia.dev/rpm/ardia.repo
sudo dnf install ardia
```

On openSUSE, run

```bash
sudo zypper addrepo https://ardia.dev/rpm/ardia-zypper.repo
sudo zypper install ardia
```

For Nightly, download the new `.rpm` from [GitHub Releases](https://github.com/ardia-browser/ardia/releases) for each update. Import the signing key and check the downloaded file, replacing `<version>` with the version you downloaded.

```bash
sudo rpm --import https://ardia.dev/rpm/ardia.asc
rpm -K ./Ardia-<version>-linux-x64.rpm
```

Only proceed if the digests and signatures are OK. Install the file with `sudo dnf install ./Ardia-<version>-linux-x64.rpm` or `sudo zypper install ./Ardia-<version>-linux-x64.rpm` on openSUSE.

## Flatpak

Some things in Settings don't work in the Flatpak yet ([#15604](https://github.com/ardia-browser/ardia/issues/15604)). You can't save your Recovery Kit or show your sync code and recovery words, and you can't show, edit, delete or export saved passwords or show card numbers. Websites still get your saved passwords filled in. If you need any of the things that don't work, install the `.deb` or the AppImage instead, and don't import your passwords into the Flatpak. Installing another package doesn't bring your data along: the Flatpak keeps its own in `~/.var/app/dev.ardia.Ardia`. You can [copy it to the `.deb`](#move-to-the-deb-package).

Download the `.flatpak` from [GitHub Releases](https://github.com/ardia-browser/ardia/releases). Substitute the downloaded filename and repeat with each new release.

```bash
flatpak install --user ./Ardia-<version>-linux-x64.flatpak
```

### Move to the deb package

You can take your tabs, saved passwords, saved cards and website sign-ins with you, on the same computer and with the same user account.

1. Install the [`.deb`](#debian-and-ubuntu), in the same version as the Flatpak or a newer one. Don't open it yet.
2. Close every Ardia window, of the Flatpak and of the `.deb`. That quits Ardia. If a download is still running, wait until it has finished. Then check that both have really ended:

   ```bash
   [ "$(pgrep -u "$(id -u)" -c -f lib/ardia/)" = 0 ] && echo "Go on" || echo "Ardia is still running"
   ```

3. Check for a profile from a version before 0.2.50. Those versions used another folder, and newer ones keep using it if it's there:

   ```bash
   test -e "${XDG_CONFIG_HOME:-$HOME/.config}/ardia/Local State" -o -e "$HOME/.var/app/dev.ardia.Ardia/config/ardia/Local State" && echo "Stop" || echo "Go on"
   ```

   If it says "Stop", these steps don't cover your case yet: your passwords, cards and sign-ins wouldn't come along. Leave everything as it is and tell us in [#15604](https://github.com/ardia-browser/ardia/issues/15604).
4. If you've used the `.deb` or the AppImage before, `~/.local/share/ardia-gpui` already exists. Move it out of the way first. The new name has the date and time in it, so nothing is overwritten:

   ```bash
   mv "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui" "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui-before-$(date +%Y%m%d-%H%M%S)"
   ```

5. Copy the Flatpak's data. If that folder still exists, this copies nothing and tells you so:

   ```bash
   mkdir -p "${XDG_DATA_HOME:-$HOME/.local/share}"
   test -e "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui" && echo "Do step 4 first" || cp -a ~/.var/app/dev.ardia.Ardia/data/ardia-gpui "${XDG_DATA_HOME:-$HOME/.local/share}/"
   ```

6. Open the `.deb` with `/usr/bin/ardia` in a terminal, because the app menu may show both packages as Ardia. Check that everything is there. Only then remove the Flatpak with `flatpak uninstall dev.ardia.Ardia`. That keeps the Flatpak's data in `~/.var/app/dev.ardia.Ardia`, so you still have a copy.

Your extensions come along with their permissions. An extension that you allowed to open local files can reach more files in the `.deb` than in the Flatpak, so turn that off first if you don't want it.

[Config files](/config) that you put in yourself, such as `config.json`, themes and plugins, aren't copied. The Flatpak keeps them in `~/.var/app/dev.ardia.Ardia/config/ardia`.

To go back to what you had before, close every Ardia window, check it as in step 2 and swap the folders. Put in the date and time from the folder's name:

```bash
mv "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui" "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui-from-flatpak-$(date +%Y%m%d-%H%M%S)" &&
mv -T "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui-before-<date>" "${XDG_DATA_HOME:-$HOME/.local/share}/ardia-gpui"
```

We tested this on Ubuntu 24.04 with GNOME.

## NixOS

On **x86-64** or **ARM64** NixOS or any Linux with Nix flakes enabled, Ardia's flake packages the official Linux tarball. Nothing is compiled from source. To try Stable without installing it, run

```bash
nix run "github:ardia-browser/ardia?dir=packaging/nix"
```

For Nightly, quit Ardia first and run `nix run "github:ardia-browser/ardia?dir=packaging/nix#nightly"`. Nightly also moves to a stable release when that is newer. Both channels use the same profile.

### Install with a flake

Add Ardia as an input next to your `nixpkgs` input.

```nix
inputs.ardia = {
  url = "github:ardia-browser/ardia?dir=packaging/nix";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

Add `ardia` to your outputs function's arguments, for example `outputs = { nixpkgs, ardia, ... }: ...`. Then add one of these modules to the matching `modules` list.

For NixOS:

```nix
({ pkgs, ... }: {
  environment.systemPackages = [ ardia.packages.${pkgs.stdenv.hostPlatform.system}.default ];
})
```

For Home Manager:

```nix
({ pkgs, ... }: {
  home.packages = [ ardia.packages.${pkgs.stdenv.hostPlatform.system}.default ];
})
```

For Nightly, replace `.default` with `.nightly`. Install only one channel, because both provide the same commands and desktop files. Rebuild your configuration and run `ardia`. Ardia doesn't change your default browser.

Ardia needs a Vulkan driver. On NixOS, set `hardware.graphics.enable = true;` in your system configuration and install your GPU's drivers. On other distributions, install Vulkan drivers with the system package manager. Run a Secret Service provider such as GNOME Keyring in your desktop session. The browser uses Chromium's user namespace sandbox and won't start without it.

### Update with Nix

Nix updates Ardia, not its built-in updater. In your configuration directory, run

```bash
nix flake update ardia
```

Use your input's name if it isn't `ardia`, then rebuild your configuration and restart Ardia. To roll back, revert the change to `flake.lock` and rebuild.

If you use `nix run`, quit Ardia and add `--refresh`, for example `nix run --refresh "github:ardia-browser/ardia?dir=packaging/nix"`.

The flake can trail a new release by a short time, so an update notification may arrive before `nix flake update` picks it up. To switch channels, change `.default` or `.nightly` in your configuration and set **Settings › General › Updates › Update channel** in Ardia to match.

## AppImage and tarball

For a portable copy, download the [AppImage from GitHub Releases](https://github.com/ardia-browser/ardia/releases), make it executable with `chmod +x` and run it. Ubuntu 24.04 and later restrict the user namespaces it needs, so use the `.deb` there.

For a system-wide install from the [tarball](https://ardia.dev/downloads/), replace `<version>` with the downloaded version.

```bash
tar xf Ardia-<version>-linux-x64.tar.xz
sudo ./ardia/install.sh
```

### Use polkit for AppImage password prompts

If Ardia can't verify your login password when you choose **Show Code** or **Show Words** in Sync settings or reveal a saved password, an administrator can enable the desktop's polkit prompt. The AppImage includes the policy but never installs it. This optional setup works on immutable distributions with a writable `/etc`, even when `/usr` is read-only.

You need polkit 126 or later with support for `/etc/polkit-1/actions` and a polkit authentication agent running in your active local desktop session.

First check the version and whether the action is already registered.

```bash
pkaction --version
pkaction --action-id dev.ardia.linux.reauthenticate --verbose
```

Continue only if the second command reports **No action with action id**. Skip these steps if Ardia is installed system-wide or `/etc/polkit-1/actions/dev.ardia.linux.policy` already exists. A local policy can override a package's policy.

**Never run the AppImage as root**, even to extract files. As your regular user, replace the filename below with your official download and extract just the policy.

```bash
image=$(realpath 'Ardia-<version>-linux-x64.AppImage')
ardia_tmp=$(mktemp -d)
policy=share/polkit-1/actions/dev.ardia.linux.policy
(cd "${ardia_tmp:?}" && "$image" --appimage-extract "$policy")
cat "$ardia_tmp/squashfs-root/$policy"
```

Check that the file contains only `dev.ardia.linux.reauthenticate`, with `auth_self` for active sessions and `no` for both other defaults. Stop if the file is missing or includes an update action. Install the reviewed file, reload polkit and verify that it reports the same defaults. The commands below use systemd. If the actions directory is new, polkit may miss changes until you reload it.

```bash
sudo install -D -o root -g root -m 0644 "$ardia_tmp/squashfs-root/$policy" /etc/polkit-1/actions/dev.ardia.linux.policy
sudo systemctl kill --kill-whom=main --signal=HUP polkit.service
pkaction --action-id dev.ardia.linux.reauthenticate --verbose
rm -r -- "${ardia_tmp:?}"
```

To undo this change or before switching to a system package, remove only the file you installed here. After reloading, check that the action is gone.

```bash
sudo rm -- /etc/polkit-1/actions/dev.ardia.linux.policy
sudo systemctl kill --kill-whom=main --signal=HUP polkit.service
pkaction --action-id dev.ardia.linux.reauthenticate --verbose
```
