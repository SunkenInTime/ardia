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
  keyboard-build)
    out=${1:?expected an output directory}
    mkdir -p "$out"
    manifest=$(mktemp)
    trap 'rm -f "$manifest"' EXIT
    cargo test --locked --workspace --exclude gpui_platform --no-run --test question_keeps_keyboard --test appkit_main_thread --message-format=json-render-diagnostics > "$manifest"
    for name in question_keeps_keyboard appkit_main_thread; do
      binary=$(jq -ers --arg name "$name" '
        [.[] | select(.reason == "compiler-artifact" and .target.name == $name and .target.kind == ["test"]) | .executable] | unique |
        if length == 1 then .[0] else error("expected one executable for " + $name) end
      ' "$manifest")
      cp "$binary" "$out/$name"
    done
    ;;
  keyboard)
    if [[ -z "${APPKIT_TEST_DIR:-}" ]]; then
      exec cargo test --locked -p gpui_macos --test question_keeps_keyboard "$@"
    fi
    for name in question_keeps_keyboard appkit_main_thread; do
      chmod +x "$APPKIT_TEST_DIR/$name"
      "$APPKIT_TEST_DIR/$name"
    done
    ;;
  *) echo "Unknown desktop check: $task" >&2; exit 64 ;;
esac
