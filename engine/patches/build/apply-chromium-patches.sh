#!/usr/bin/env bash
# The `chromium` and `layer` lines of engine/patches/series, in order, then the generated offline page. Step 4 runs it
# after step 3: the patches are made against Helium's tree. The base is captured first, then
# engine/scripts/ci/sync_tree.py brings the tree to the series from that base, writing only the files whose bytes
# differ, so a fresh tree gets the whole series and a warm one, built from an earlier series, moves to this one (a hook
# moved between a layer and a patch included) without its untouched files' mtimes changing. sync_tree.py --preflight
# checks every directory the sync writes in, tree and base, before capture-base writes the base.
set -euo pipefail
source "$(dirname "$0")/step-guard.sh" "$@"
source "$(dirname "$0")/env.sh"
export CHROMIUM_SRC="$CB/chromium_git/chromium/src"
sync=(python3 -I "$AC_REPO/engine/scripts/ci/sync_tree.py" --src "$CHROMIUM_SRC" --base "$AC_SERIES_BASE"
  --platform "$AC_TARGET_OS" --cpu "$AC_TARGET_CPU")
"${sync[@]}" --preflight
python3 "$AC_REPO/engine/patches/series.py" capture-base
"${sync[@]}"
"$(dirname "$0")/game-resource.sh" --apply
