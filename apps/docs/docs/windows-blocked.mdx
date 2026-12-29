---
title: "Windows blocked Ardia"
description: "Why Windows can stop Ardia from starting or installing (errors 4551, 1260 and 577), what you can do, and how to remove Ardia."
date: "2026-12-22"
category: "Help"
categoryOrder: 6
categoryIcon: "life-buoy"
order: 2
---
# Windows blocked Ardia

If Ardia can't start, install or update and Windows gives error **4551** or **1260**, a security policy on your PC blocked it. **Installing Ardia again won't help**, even if an older Ardia's message suggests it.

These errors are blocks too:

- **786:** a security policy, like 1260.
- **4556**, **4557**, **4558**, **4580** and **4582:** the file's reputation.
- **4559** and **4581:** Windows couldn't finish checking the file. Check your internet connection and try again later.

Error **577** is different: a damaged or incomplete file causes it too. Install the latest version from [ardia.dev/downloads](https://ardia.dev/downloads/) once. If the error comes back, a policy blocked Ardia, and the rest of this page applies.

## Why it happens

Ardia for Windows isn't signed yet. A signature is how Windows checks who made an app, and some PCs block apps without one:

- **Smart App Control** in Windows 11 blocks unsigned apps that Microsoft doesn't know well enough.
- **A policy set by your organization** can allow only approved apps on a work or school PC.

Each Ardia update is a new file to Windows, so an update can be blocked even if the version before it worked.

## What you can do

- **On a work or school PC:** ask your IT team whether they can allow Ardia. Give them the error number.
- **On your own PC with Smart App Control:** Microsoft offers no way to allow a single app, so Ardia can't run there until it's signed. Follow [issue #12533](https://github.com/ardia-browser/ardia/issues/12533) for news.

We don't recommend turning off Windows security features to run Ardia.

Your bookmarks, history and passwords stay on your PC while Ardia is blocked.

## Remove Ardia

Try **Settings › Apps › Installed apps** in Windows first (**Apps & features** on Windows 10). If Windows blocks the uninstaller too, you can try starting **unins000** (not **unins000.dat**) in `%LOCALAPPDATA%\Programs\Ardia` yourself. Windows may block that as well. If it does, remove Ardia by hand. You don't need to be an administrator.

1. If Ardia is your default browser, choose another one in **Settings › Apps › Default apps**. Then quit Ardia if it's open.
2. Press <kbd>Win</kbd> <kbd>R</kbd>, paste `%LOCALAPPDATA%\Programs` and press <kbd>Enter</kbd>. If you pointed `--data-dir` or `ARDIA_DATA_DIR` inside `%LOCALAPPDATA%\Programs\Ardia`, move that data folder to another location (not `%LOCALAPPDATA%\Ardia`) and update the path first. Delete the **Ardia** folder there. Your data is in another **Ardia** folder, `%LOCALAPPDATA%\Ardia`, so don't delete that one in this step. If Windows says a file is in use, end every **Ardia** entry in Task Manager and try again.
3. Press <kbd>Win</kbd> <kbd>R</kbd>, paste `%APPDATA%\Microsoft\Windows\Start Menu\Programs` and press <kbd>Enter</kbd>. Delete the **Ardia** shortcut, and **Ardia Notifications** if it's there. Delete the **Ardia** shortcut on your desktop too, if you have one. If Ardia is pinned to the taskbar, right-click it there and unpin it.
4. Open the Start menu, type **PowerShell** and open **Windows PowerShell**, but not as administrator. Paste this and press <kbd>Enter</kbd>. If Windows warns that you're pasting several lines, that's expected here, so choose to paste anyway.

   ```powershell
   Remove-Item -LiteralPath "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{47A92F18-32B0-4548-A1EF-72C217FE1836}_is1" -Recurse -ErrorAction SilentlyContinue
   Remove-Item -LiteralPath "HKCU:\Software\Clients\StartMenuInternet\Ardia" -Recurse -ErrorAction SilentlyContinue
   Remove-Item -LiteralPath "HKCU:\Software\Classes\ArdiaHTM" -Recurse -ErrorAction SilentlyContinue
   Remove-Item -LiteralPath "HKCU:\Software\Classes\ArdiaPDF" -Recurse -ErrorAction SilentlyContinue
   Remove-Item -LiteralPath "HKCU:\Software\Classes\AppUserModelId\Ardia.Browser" -Recurse -ErrorAction SilentlyContinue
   Remove-ItemProperty -LiteralPath "HKCU:\Software\RegisteredApplications" -Name "Ardia" -ErrorAction SilentlyContinue
   Remove-ItemProperty -LiteralPath "HKCU:\Software\Classes\.pdf\OpenWithProgids" -Name "ArdiaPDF" -ErrorAction SilentlyContinue
   foreach ($name in "Ardia", "Ardia WebUI") { $run = (Get-ItemProperty -LiteralPath "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "$name" -ErrorAction SilentlyContinue).$name; if (($run -replace '"' -replace '\s+--ardia-shell=(webui|rnw)$') -eq "$env:LOCALAPPDATA\Programs\Ardia\Ardia.exe") { Remove-ItemProperty -LiteralPath "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run", "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" -Name "$name" -ErrorAction SilentlyContinue } }
   foreach ($type in ".htm", ".html", ".shtml", ".svg", ".webp", ".xht", ".xhtml") { Remove-ItemProperty -LiteralPath "HKCU:\Software\Classes\$type\OpenWithProgids" -Name "ArdiaHTM" -ErrorAction SilentlyContinue }
   ```

   This removes Ardia from the installed apps list, from the browsers and file types Windows knows, from the apps that open when you sign in, and from the apps that send notifications. It's safe to run twice.

### Your data

The steps above keep your bookmarks, history, passwords and settings. If you install Ardia again later, it opens them again.

To erase them as well, follow those steps first. **You can't undo this.** It deletes your saved passwords, bookmarks and tabs on this PC for good, and while Windows blocks Ardia, you can't open it to export them first.

<Callout type="warning">
  If you use [Sync](/sync), this also deletes this PC's key to your synced data. The files in your sync folder stay, but they're locked. Before you go on, make sure you have your 24-word recovery phrase or another device that's still syncing. Without either, nobody can unlock those files, so stop here and don't erase anything.
</Callout>

1. Press <kbd>Win</kbd> <kbd>R</kbd>, paste `%LOCALAPPDATA%` and press <kbd>Enter</kbd>. Delete the **Ardia** folder, and **Ardia GPUI** and **Ardia WebUI** if they're there. If you chose your own data folder with `--data-dir` or `ARDIA_DATA_DIR`, delete that one too. If it also holds anything that isn't Ardia's, keep that and delete the rest.
2. Press <kbd>Win</kbd> <kbd>R</kbd>, paste `%USERPROFILE%` and press <kbd>Enter</kbd>. If there's a **.config** folder, open it and delete only the **ardia** folder inside. It holds your config files, themes and plugins.
3. Only if you used Ardia 0.2.47 or earlier: press <kbd>Win</kbd> <kbd>R</kbd>, paste `%APPDATA%`, press <kbd>Enter</kbd> and delete the **Ardia** folder. Then open **Credential Manager** in Control Panel, choose **Windows Credentials** and remove every entry that starts with **Ardia Connected Accounts**. There can be several.
4. Delete those folders from the Recycle Bin too. Then paste this in PowerShell and press <kbd>Enter</kbd>. It removes the settings Ardia keeps in the Windows registry for your profiles:

   ```powershell
   Remove-Item -LiteralPath "HKCU:\Software\Ardia" -Recurse -ErrorAction SilentlyContinue
   ```

## A different error number?

Install the latest version from [ardia.dev/downloads](https://ardia.dev/downloads/). If Ardia still can't start, [open an issue](https://github.com/ardia-browser/ardia/issues) with the full message.
