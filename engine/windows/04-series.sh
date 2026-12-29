#!/usr/bin/env bash
# Step 4 (Windows): our series on the tree engine/windows/03-helium.py left: the series base (series.py capture-base),
# then series_win.py (the `chromium` lines of engine/patches/series for every platform or naming win, then those of
# engine/windows/series-win, the engine/chromium layer and ArdiaCore's hook headers), then the offline game.
# The table of results goes
# to $CB/logs/series-win.tsv. Stops at the first patch that does not apply and fails; the patches after it are listed
# as not reached, so a run after the fix resumes from that patch.
# Usage: engine/windows/04-series.sh --apply | --help (under the chromium lock)
set -euo pipefail
source "$(dirname "$0")/env.sh"
source "$AC_MAC_BUILD_DIR/step-guard.sh" "$@"
export CHROMIUM_SRC="$CB/chromium_git/chromium/src" AC_SERIES_BASE="$CB/series-base"
python3 "$AC_REPO/engine/patches/series.py" capture-base
status=0
python3 "$(dirname "$0")/series_win.py" apply --report "$CB/logs/series-win.tsv" || status=$?
"$AC_MAC_BUILD_DIR/game-resource.sh" --apply
exit "$status"
