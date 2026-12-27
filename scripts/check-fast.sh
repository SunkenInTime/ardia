#!/usr/bin/env bash
# Usage: scripts/check-fast.sh [--all-files] [--no-clippy] [--no-fmt]
# Cheap static checks for the GPUI app, meant to finish in about a minute on a warm target dir:
#   1. ast-grep pattern rules (scripts/lint-patterns.sh --test) and the render-reach pass (scripts/lint-render-reach.mjs)
#   2. cargo clippy on our crates with the workspace lints, --all-targets, -D warnings (third_party is not linted)
#   3. rustfmt --check on .rs files under crates/ and third_party/ changed since the last run, plus last run's failures (--all-files checks every file)
# Outside CI, on a Mac whose `xcrun -sdk macosx metal` fails, clippy adds `--features <dep>/runtime_shaders` for the crates
# that build GPUI's Metal shaders (scripts/lib/runtime-shaders.sh, shared with gpui-checks.sh). GPUI_CHECKS_RUNTIME_SHADERS=1|0 forces it.
# On a Mac outside CI, clippy also selects ardia-test-features, so it reuses what a workspace build or gpui-checks.sh compiled.
# Honours CARGO_TARGET_DIR and CARGO_BUILD_JOBS. Exits 1 when any step fails.
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
. "$root/scripts/lib/runtime-shaders.sh"
. "$root/scripts/lib/rust-format.sh"

clippy=1
fmt=1
all_files=0
for arg in "$@"; do
  case "$arg" in
    --no-clippy) clippy=0 ;;
    --no-fmt) fmt=0 ;;
    --all-files) all_files=1 ;;
    -h|--help) sed -n '2,11s/^# \{0,1\}//p' "$0"; exit 0 ;;
    *) echo "check-fast: unknown option $arg" >&2; exit 2 ;;
  esac
done

crates=(
  ardia-theme ardia-state ardia-sync-merge ardia-omnibox ardia-content-rules ardia-engine ardia-engine-ipc ardia-ui ardia-app ardia-telemetry ardia-profile ardia-shell ardia-import-readers ardia-fs ardia-platform ardia-sync ardia-webkit ardia-storage
  ardia-crypto ardia-ffi ardia-import-core ardia-import-ffi ardia-sync-core ardia-sync-vectors
  ardia-update-core ardia-update-ffi ardia-shell-migration ardia-apple-ffi
)

scratch="$(mktemp -d "${TMPDIR:-/tmp}/check-fast.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
started=$(date +%s)
failed=()

step() {
  local name="$1"
  shift
  local began=$(date +%s)
  if "$@" >"$scratch/$name.log" 2>&1; then
    echo "ok   $name ($(( $(date +%s) - began ))s)" >"$scratch/$name.status"
  else
    echo "FAIL $name ($(( $(date +%s) - began ))s)" >"$scratch/$name.status"
  fi
}

step patterns scripts/lint-patterns.sh --test &
step reach node scripts/lint-render-reach.mjs &

state_dir="${CARGO_TARGET_DIR:-$root/target}/check-fast"
mkdir -p "$state_dir"
fmt_stamp="$state_dir/fmt-stamp"
fmt_failed="$state_dir/fmt-failed-names"
touch "$scratch/fmt-stamp-next"

fmt_check() {
  local status=0 failed_files="$scratch/fmt-failed"
  : >"$failed_files"
  "$@" >"$scratch/fmt-output" 2>&1 || status=$?
  cat "$scratch/fmt-output"
  sed -n 's|^Diff in \(.*\):[0-9]*:$|\1|p' "$scratch/fmt-output" | without_root "$(pwd -P)" | tr '\n' '\0' >>"$failed_files"
  each_once <"$failed_files" >"$fmt_failed"
  if [ "$status" -eq 0 ] || [ "$all_files" -eq 0 ]; then mv "$scratch/fmt-stamp-next" "$fmt_stamp"; fi
  return $status
}

each_once() {
  perl -0ne 'print unless $seen{$_}++'
}

changed_files() {
  {
    git diff -z --name-only HEAD -- 'crates/*.rs' 'third_party/*.rs'
    git ls-files -z --others --exclude-standard -- 'crates/*.rs' 'third_party/*.rs'
  } | while IFS= read -r -d '' file; do
    [ "$fmt_stamp" -nt "$file" ] || printf '%s\0' "$file"
  done
}

if [ "$fmt" -eq 1 ] && [ "$all_files" -eq 1 ]; then
  step fmt fmt_check check_format 2024 'crates/*.rs' 'third_party/*.rs' &
elif [ "$fmt" -eq 1 ]; then
  [ -f "$fmt_failed" ] || rm -f "$fmt_stamp"
  { changed_files; [ ! -f "$fmt_failed" ] || cat "$fmt_failed"; } | each_once >"$scratch/fmt-wanted"
  if [ -s "$scratch/fmt-wanted" ]; then
    step fmt fmt_check check_files 2024 <"$scratch/fmt-wanted" &
  else
    mv "$scratch/fmt-stamp-next" "$fmt_stamp"
    : >"$fmt_failed"
    echo "ok   fmt (nothing changed since the last check)" >"$scratch/fmt.status"
  fi
fi

if [ "$clippy" -eq 1 ]; then
  packages=()
  selected=()
  for crate in "${crates[@]}"; do [ -d "crates/$crate" ] && packages+=(-p "$crate") && selected+=("$crate"); done
  if [ "$(uname -s)" = Darwin ] && [ -z "${CI:-}" ]; then packages+=(-p ardia-test-features); fi
  if set_shader_flags ${selected[@]+"${selected[@]}"}; then
    step clippy cargo clippy ${packages[@]+"${packages[@]}"} ${shader_flags[@]+"${shader_flags[@]}"} --no-deps --all-targets --message-format=short -- -D warnings
  else
    echo "FAIL clippy (cargo metadata failed)" >"$scratch/clippy.status"
    : >"$scratch/clippy.log"
  fi
fi
wait

for name in patterns reach fmt clippy; do
  [ -f "$scratch/$name.status" ] || continue
  status="$(cat "$scratch/$name.status")"
  echo "$status"
  case "$status" in
    FAIL*)
      failed+=("$name")
      case "$name" in
        clippy) grep -E '^(crates|error|warning)' "$scratch/$name.log" | grep -v '^warning: build failed' | awk 'NR <= 60' ;;
        fmt) head -80 "$scratch/$name.log" ;;
        *) tail -60 "$scratch/$name.log" ;;
      esac
      ;;
    *)
      case "$name" in
        patterns|reach) tail -1 "$scratch/$name.log" | sed 's/^/     /' ;;
      esac
      ;;
  esac
done

echo "check-fast: $(( $(date +%s) - started ))s"
if [ ${#failed[@]} -gt 0 ]; then
  echo "check-fast: failed: ${failed[*]}"
  exit 1
fi
