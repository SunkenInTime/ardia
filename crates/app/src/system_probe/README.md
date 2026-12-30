# Default browser in Settings

On Windows the poll tells the worker when to stop waiting. The final probe decides whether to accept the choice or honor a pending retry because the registered copy or the selected browser can change between reads (#18066). Even a failed launch refreshes the cached status.

## Reading the counts

The counters use the consent in effect when the user clicked. Background instances skip the request.

- `default_browser_prompts_opened` counts requests handed to the OS. Windows counts successful launches of Default Apps, including reopens. Linux counts a successful `xdg-settings set`, even when no chooser appears. macOS counts one submission to NSWorkspace for the HTTP and HTTPS pair. Its API returns no launch status, so a later callback error can still follow a submission. A missing bundle URL, failed Windows launch, failed Linux command or coalesced click adds nothing.
- `default_browser_prompts_accepted` counts at most one confirmed choice per worker. On macOS both scheme completions must succeed and the final probe must confirm Ardia. A failed Windows retry can still observe a choice made in the first window. A change after the worker exits updates Settings on the next probe without adding an acceptance.

A single Windows choice can follow several opens. Dividing accepted by opened therefore gives a different measure from the share of people who switched.

## Registering the running Linux copy

Settings and first launch check the first `applications/ardia.desktop` in XDG search order. A broken, hidden or mismatched entry masks lower-priority copies. Settings leaves out the action until that entry can open HTTP and HTTPS in this installation. First launch leaves the associations alone and logs how to register the copy. Flatpak has a separate desktop ID and is tracked in #3643.

After an in-place upgrade, Ardia uses the install path it recorded at startup. Ardia skips the private share directory the Nix wrapper prepends to `XDG_DATA_DIRS` because it can mask the active profile (#18548). Register Ardia in the profile or your user applications folder. A new Nix generation has a different store path. Start it from a fresh desktop session if an old wrapper's environment still takes precedence.

For a tarball, run its `install.sh` and start the installed launcher. For a manual entry, copy the full `MimeType` line in [the Linux registration steps](../../../../scripts/build/linux/linux-port.md#default-browser-launch-at-login-and-links-to-other-apps). The executable must work as a plain first word because `xdg-settings` 1.2.1 treats quotes literally (#18548). For a path with spaces, symlink the AppImage or the entire extracted tarball directory. Direct launches may include common display and rendering switches such as `--ozone-platform=wayland`. Shell commands, profile overrides and unrecognized arguments cannot be verified and are ignored.

Linux writes allow 12 seconds beyond the normal 10-second deadline because `xdg-settings` can wait four seconds each while adding HTML, about and unknown handlers to a local HTTP/HTTPS entry (#18548). For a local file with action groups, require all five types up front because the tool appends repairs to the last group. System entries need only the two web schemes.

The status probe and the write use the same eligibility check. If XDG cannot safely use an entry, Settings omits the action and the launch counter skips it even when that desktop ID is already selected (#18548).

Use Unix line endings and a newline at the end of the `Exec=` line. Otherwise the generic `xdg-open` reader can launch a lower-priority copy even when `xdg-settings check` reports success (#18548). Keep arguments free of backslash escapes and start every group header at the first column so the readers agree on arguments and group boundaries.

Set `XDG_DATA_HOME` and each `XDG_DATA_DIRS` component to a literal absolute path. The shell helpers split on colons, expand wildcards and resolve relative paths from the caller's working directory. Ardia stops at an ambiguous path before a match. An unset or empty data home still defaults to `$HOME/.local/share` (#18548).

Ardia declines a registration after an empty component in `XDG_DATA_DIRS` (#18548). The generic opener searches `/applications` there, while GIO can search the calling app's working directory. Remove leading or doubled colons to make the result independent of the caller. Leaving the entire variable unset or empty still uses the standard system directories.

Use an absolute launcher in `Exec` (#18612). Even with only absolute directories on `PATH`, another app opening a link can find a different `ardia` first. An optional `TryExec` only checks availability. For a bare name there, lookup stops at the first empty or relative `PATH` component before the match (#18548).

Outside Flatpak, Ardia looks up `xdg-settings` on its own `PATH` before each check or write (#18548). It skips files the current user cannot execute and runs the first usable match only if its path is absolute. This check covers only `xdg-settings`. The separate `xdg-mime` and link router queries and commands run by the script still use the inherited `PATH`.

When a direct entry is missing, generic `xdg-open` searches non-hidden subdirectories before moving to the next XDG data directory (#18548). Ardia declines a later registration if an earlier folder contains a nested `ardia.desktop` or the search cannot finish within 32 directory levels and 8,192 entries. The limits bound work on the probe thread even when directory symlinks form a loop.

## Open at Login on Linux

Settings shows what the next login would do right now. An `autostart/ardia.desktop` that starts this copy shows on, whichever of its programs it names, and turning it off removes the file (#18635). One with extra options, such as `ardia --ozone-platform=wayland`, isn't recognized and shows off. An entry whose program this user can't run shows off (#18605).
