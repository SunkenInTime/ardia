#!/bin/bash
set -euo pipefail
REPO=$(cd "$(dirname "$0")/../../../.." && pwd)
export FIXES_SCRATCH=${FIXES_SCRATCH:-$HOME/ardia-scratch/video-fixes}
export BEFORE_APP=${BEFORE_APP:-$FIXES_SCRATCH/before/Ardia.app}
export AFTER_APP=${AFTER_APP:-$FIXES_SCRATCH/after/Ardia.app}
mkdir -p "$FIXES_SCRATCH"
node "$REPO/apps/videos/scripts/fixes/sessions-0251n5.mjs" "$FIXES_SCRATCH"
[ $# -gt 0 ] || set -- n5player n5size n5switch n5newtab
exec node "$REPO/apps/videos/scripts/fixes/desktop-run.mjs" "$@"
