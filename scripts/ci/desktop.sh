#!/usr/bin/env bash
set -euo pipefail
task=${1:?expected a desktop check}
shift
case "$task" in
  linux-build) exec scripts/build/linux/build.sh "$@" ;;
  linux-smoke) exec python3 -I scripts/build/linux/browser_slot.py --dir "$RUNNER_TEMP/browser-slots" -- timeout -k 30s 10m scripts/build/linux/keyring-session node scripts/build/linux/smoke.mjs "$@" ;;
  stage-ubo)
    vendor="${GPUI_TARGET_DIR:?}/gpui-ubo"
    node scripts/build/ubo/seed.mjs --check --blocker "$RUNNER_TEMP/ubo-seeded/ext"
    mkdir -p "$vendor"
    rm -rf "$vendor/ubo"
    mv "$RUNNER_TEMP/ubo-seeded" "$vendor/ubo"
    ;;
  macos-ux) exec node tools/checks/ux-invariants.mjs "$@" ;;
  invariants) exec node tools/checks/invariants.test.mjs "$@" ;;
  keyboard) exec cargo test --locked -p gpui_macos --test question_keeps_keyboard "$@" ;;
  *) echo "Unknown desktop check: $task" >&2; exit 64 ;;
esac
