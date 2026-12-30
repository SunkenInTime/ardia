#!/usr/bin/env bash
# The GPUI crates checks, exactly as .github/workflows/gpui.yml runs them. Run it before pushing port changes.
#
#   scripts/check.sh [options] [fmt|lint|check|clippy|test|bundle|attached|dialogs|apphost]...   the steps (default: fmt lint clippy test bundle)
#
#   --touched        test only the crates changed since origin/main (all of them when Cargo.toml, Cargo.lock or gpui changed),
#                    or since the stacked base `git config branch.<branch>.ardiaBase <base>` names
#   --crates a,b     test only these crates (`all` for every crate, `none` for none)
#   --print-touched  print the touched crates as a --crates value
#
# On a Mac outside CI the run goes through scripts/dev/agent/run: a free cargo slot here (the check lane, or the build lane
# when bundle is a step), else the Agent check workflow on CI. With
# GPUI_CHECKS_OUT set it stays local. GPUI_CHECKS_CI=1 sends it straight to CI (a test that fails only because of this
# Mac, such as FSEvents under load). GPUI_CHECKS_HERE=1 runs it in this shell without a slot; scripts/dev/agent/run --local
# sets it, so `scripts/dev/agent/run --local -- scripts/check.sh` checks in the slot --local took.
#
# lint starts with the file and struct size rule of tools/checks/invariants.test.mjs, which takes seconds; in CI only the
# Agent check runs it here, since a pull request's own checks run that whole file.
# check compiles every crate in the workspace, third_party/gpui included, with all its targets.
# fmt checks every tracked or new .rs file, whatever --crates says: all workspace members, then the files cargo fmt can't
# reach (crates outside the workspace, proofs, modules declared in a macro). The
# vendored PDF engine in plugins/pdf-viewer/engine keeps its upstream format.
# Linux and Windows run check, clippy and test; bundle runs on macOS. On Windows the test groups
# run without scripts/dev/agent/deadline, whose process-tree walk needs ps -A (Git Bash lacks it); the CI job timeout bounds them.
# attached runs this OS's fake-host harness for GPUI attached to a host loop (Linux under xvfb-run, Windows, macOS).
# Outside CI, on a Mac whose `xcrun -sdk macosx metal` fails (Command Line Tools only, or no Metal Toolchain), check,
# clippy, test, attached and dialogs pass `--features <dep>/runtime_shaders` for the selected crates that build GPUI's
# Metal shaders, so they compile at run time instead. GPUI_CHECKS_RUNTIME_SHADERS=1 or 0 forces it on or off.
# On a Mac outside CI, clippy, test, attached and dialogs also select test-features, so each of them resolves the
# same features as the workspace and reuses its build instead of compiling gpui and Ardia's crates once per selection.
# CARGO_TARGET_DIR is honoured; bundle writes Ardia.app to $GPUI_CHECKS_OUT (default: a temporary folder).
set -euo pipefail
case "${1:-}" in -h | --help) awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"; exit 0 ;; esac
repo="$(cd "$(dirname "$0")/.." && pwd -P)"
export GIT_NO_REPLACE_OBJECTS=1 GIT_GRAFT_FILE=/dev/null
. "$repo/scripts/lib/current-copy.sh"
. "$repo/scripts/lib/runtime-shaders.sh"
. "$repo/scripts/lib/rust-format.sh"
refuse_old_copy "$0"
cd "$repo"
all_crates=(app app-host state sync-merge sync-protocol omnibox content-rules engine engine-ipc ui theme telemetry flight-recorder profile shell import-readers fs platform units doctor sync webkit storage)
rust_inputs=(crates third_party/gpui Cargo.toml Cargo.lock rust-toolchain.toml rustfmt.toml clippy.toml)

package_flags() {
  local name
  for name in "$@"; do printf -- '-p\n%s\n' "$name"; done
}

structure_rule="^Rust files stay within 600 production lines and structs within three bool fields$"
empty_tree=4b825dc642cb6eb9a060e54bf8d69288fbee4904

change_base() {
  local branch stacked="" base=""
  branch="$(git symbolic-ref -q HEAD)" || branch=""
  branch="${branch#refs/heads/}"
  if [ -n "$branch" ]; then stacked="$(git config --get "branch.$branch.ardiaBase")" || stacked=""; fi
  if [ -n "$stacked" ]; then
    if base="$(git merge-base "refs/remotes/origin/$stacked" HEAD 2>/dev/null)"; then
      echo "==> measuring against origin/$stacked at ${base:0:10} (this branch's stacked base)" >&2
      echo "$base"
      return
    fi
    echo "check: measuring against origin/main: branch.$branch.ardiaBase names $stacked, but origin/$stacked isn't here or shares no history (fetch it, or unset ardiaBase once that branch has merged)" >&2
  fi
  git merge-base origin/main HEAD 2>/dev/null || echo "$empty_tree"
}

working_tree() {
  local index path present=()
  for path in "${rust_inputs[@]}"; do
    if [ -e "$path" ] || git ls-files --error-unmatch -- "$path" >/dev/null 2>&1; then present+=("$path"); fi
  done
  index="$(mktemp "${TMPDIR:-/tmp}/check-index.XXXXXX")"
  cp -p "$(git rev-parse --git-path index)" "$index" 2>/dev/null || true
  GIT_INDEX_FILE="$index" git add -A -- ${present[@]+"${present[@]}"} && GIT_INDEX_FILE="$index" git write-tree
  local status=$?
  rm -f "$index"
  return $status
}

own_changes() {
  local meta path sha
  git diff --raw -z --no-renames --no-abbrev "$1" "$2" -- "${rust_inputs[@]}" |
    while IFS= read -r -d '' meta && IFS= read -r -d '' path; do
      read -r _ _ _ sha _ <<<"$meta"
      printf 'change %s %s\n' "$sha" "$path"
    done
}

touched_crates() {
  local changes line path name names="" saw_change=0
  changes="$(own_changes "$(change_base)" "$(working_tree)")" || { echo all; return; }
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    saw_change=1
    path="${line#change * }"
    case "$path" in
      crates/*/*) name="${path#crates/}"; names="$names${name%%/*}"$'\n' ;;
      *) echo all; return ;;
    esac
  done <<<"$changes"
  if [ "$saw_change" = 1 ] && [ -z "$names" ]; then
    echo all
    return
  fi
  printf '%s' "$names" | sort -u
}

require_crates_arg() {
  local raw="$1"
  local parts=()
  local token
  case "$raw" in
    *$'\n'* | *$'\r'*)
      echo "check: --crates must be a single line (got multiline value)" >&2
      exit 64
      ;;
    "")
      echo "check: --crates needs a crate list, 'all', or 'none' (got empty)" >&2
      exit 64
      ;;
    all | none)
      printf '%s' "$raw"
      return
      ;;
    ,* | *, | *,,*)
      echo "check: --crates has an empty entry in '$raw'" >&2
      exit 64
      ;;
  esac
  IFS=, read -r -a parts <<<"$raw"
  if [ ${#parts[@]} -eq 0 ]; then
    echo "check: --crates needs a crate list, 'all', or 'none' (got empty)" >&2
    exit 64
  fi
  for token in "${parts[@]}"; do
    if [ "$token" = all ] || [ "$token" = none ] || [[ ! "$token" =~ ^[A-Za-z0-9_][A-Za-z0-9_-]*$ ]]; then
      echo "check: invalid crate name '$token' in --crates" >&2
      exit 64
    fi
  done
  printf '%s' "${parts[*]}"
}

known_steps=(fmt lint check clippy test bundle attached dialogs apphost)

refuse_unknown_steps() {
  local arg known
  while [ $# -gt 0 ]; do
    case "$1" in
      --crates) shift 2 || return 0 ;;
      -*) shift ;;
      *) break ;;
    esac
  done
  for arg in "$@"; do
    for known in "${known_steps[@]}"; do [ "$arg" = "$known" ] && continue 2; done
    echo "check: no step '$arg' (${known_steps[*]}); nothing ran" >&2
    exit 64
  done
}
refuse_unknown_steps "$@"

if [ -z "${GPUI_CHECKS_HERE:-}${CI:-}" ] && { [ "$(uname -s)" = Darwin ] || [ -n "${GPUI_CHECKS_CI:-}" ]; } && [ -x "$repo/scripts/dev/agent/run" ]; then
  case " $* " in
    *" --print-touched "*) ;;
    *)
      lane=(--check)
      case " $* " in
        *" bundle "*) ;;
        *)
          named=0
          for arg in "$@"; do case "$arg" in fmt | lint | check | clippy | test) named=1 ;; esac; done
          [ "$named" = 1 ] || lane=()
          ;;
      esac
      case " $* " in *" bundle "*) lane=() ;; esac
      where=()
      [ -n "${GPUI_CHECKS_CI:-}" ] && where=(--ci)
      [ -n "${GPUI_CHECKS_OUT:-}" ] && where=(--local)
      GPUI_CHECKS_HERE=1 exec "$repo/scripts/dev/agent/run" ${lane[@]+"${lane[@]}"} ${where[@]+"${where[@]}"} -- "$repo/scripts/check.sh" "$@"
      ;;
  esac
fi

scope=all
while [ $# -gt 0 ]; do
  case "$1" in
    --print-touched)
      touched="$(touched_crates | paste -sd, -)"
      if [ "$touched" = all ]; then echo all; elif [ -z "$touched" ]; then echo none; else echo "$touched"; fi
      exit 0
      ;;
    --touched) scope=touched; shift ;;
    --crates)
      [ $# -ge 2 ] || { echo "check: --crates needs a list" >&2; exit 64; }
      scope="$(require_crates_arg "$2")"; shift 2 ;;
    --crates=*) scope="$(require_crates_arg "${1#--crates=}")"; shift ;;
    -*) echo "check: no option '$1'" >&2; exit 64 ;;
    *) break ;;
  esac
done

steps=("$@")
[ ${#steps[@]} -gt 0 ] || steps=(fmt lint clippy test bundle)

has_step() { [[ " ${steps[*]} " == *" $1 "* ]]; }
if [ "$scope" = touched ]; then
  scope="$(touched_crates | tr '\n' ' ')"
  scope="${scope% }"
  echo "==> touched crates: ${scope:-none}"
fi
if [ "$scope" = none ]; then scope=""; fi
if [ "$scope" = all ]; then tested=("${all_crates[@]}"); else read -r -a tested <<<"$scope" || true; fi

shared_features=()
if [ "$(uname -s)" = Darwin ] && [ -z "${CI:-}" ]; then shared_features=(-p test-features); fi
attached_display=(env GPUI_ATTACHED_REQUIRE_DISPLAY=1 xvfb-run -a -s "-screen 0 1280x1024x24 -noreset")

for step in check clippy test attached dialogs; do
  if has_step "$step"; then runtime_shaders_needed || true; break; fi
done

for step in "${steps[@]}"; do
  echo "==> $step"
  case "$step" in
    fmt) check_format "" '*.rs' ':!plugins/pdf-viewer/engine' ;;
    check)
      set_shader_flags --workspace
      cargo check --locked --workspace --all-targets ${shader_flags[@]+"${shader_flags[@]}"}
      ;;
    lint)
      if [ -z "${CI:-}" ] || [ -n "${AGENT_NONCE:-}" ]; then
        node --test --test-reporter=dot --test-name-pattern="$structure_rule" tools/checks/invariants.test.mjs
      fi
      tools/checks/lint-patterns.sh --test
      node tools/checks/lint-render-reach.mjs
      ;;
    clippy)
      if [ ${#tested[@]} -eq 0 ]; then
        echo "no touched crates to lint"
      else
        set_shader_flags "${tested[@]}"
        cargo clippy --locked --no-deps $(package_flags "${tested[@]}") ${shared_features[@]+"${shared_features[@]}"} ${shader_flags[@]+"${shader_flags[@]}"} --all-targets -- -D warnings
      fi
      ;;
    test)
      if [ ${#tested[@]} -eq 0 ]; then
        echo "no touched crates to test"
      else
        set_shader_flags "${tested[@]}"
        read -r -a flags <<<"$(package_flags "${tested[@]}" | tr '\n' ' ') ${shared_features[*]-} ${shader_flags[*]-}"
        pictures=()
        if [ -n "${CI:-}" ] && [ -z "${ARDIA_GOLDENS:-}${ARDIA_SHOTS:-}" ] && [[ " ${tested[*]} " == *" ui "* ]]; then
          case "$(uname -s)" in
            Linux | Darwin)
              listed="$(python3 -I -c 'import runpy; print(*(f"{name}={value}" for name, value in runpy.run_path("scripts/ci/test-runner.py")["golden_images_env"]().items()), sep="\n")')"
              while IFS= read -r setting; do pictures+=("$setting"); done <<<"$listed"
              ;;
          esac
        fi
        if [ "$(uname -s)" = Linux ] && { [[ " ${tested[*]} " == *" gpui_platform "* ]] || [ ${#pictures[@]} -gt 0 ]; }; then
          flags+=(--features gpui_platform/x11)
        fi
        logs="$(mktemp -d "${TMPDIR:-/tmp}/test-runner.XXXXXX")"
        stop_lanes() {
          local lane
          for lane in $(jobs -p); do kill -TERM "$lane" 2>/dev/null || true; done
          wait 2>/dev/null || true
          rm -rf "$logs"
        }
        trap 'trap "" TERM INT; stop_lanes' EXIT
        trap 'exit 130' INT
        trap 'exit 143' TERM
        macos_app=0
        check_shims=0
        if [[ " ${tested[*]} " == *" app "* ]]; then
          if [ "$(uname -s)" = Darwin ]; then macos_app=1; fi
          check_shims=${ARDIA_REQUIRE_TRANSLATE_SHIM:-0}
        fi
        cargo test --locked --no-run --message-format=json-render-diagnostics "${flags[@]}" >"$logs/build.json"
        if [ "$check_shims" = 1 ]; then
          python3 -I - "$logs/build.json" <<'PY'
import json, sys
scripts = []
for line in open(sys.argv[1]):
    try:
        message = json.loads(line)
    except ValueError:
        continue
    package = message.get("package_id", "").replace("\\", "/")
    if message.get("reason") == "build-script-executed" and ("/app#" in package or "#app@" in package):
        scripts.append(message)
if not scripts:
    sys.exit("check: cargo reported no build script for app, so the translation shim can't be checked")
if not all("translate_shim" in message.get("cfgs", []) for message in scripts):
    sys.exit("check: app built without the translation shim (swiftc failed in crates/app/build.rs), so page translation would be off")
if not all("popover_shim" in message.get("cfgs", []) for message in scripts):
    sys.exit("check: app built without the native popovers (swiftc failed in crates/app/build.rs), so they would fall back to the built-in panels")
print("==> the translation shim and the native popovers are built and linked")
PY
        fi
        groups=(race-lab rest)
        run_group() {
          local name=$1
          shift
          local start=$SECONDS
          local status=0
          local selection command
          local current="" stopped=0
          local bounded=("$repo/scripts/dev/agent/deadline" --timeout 2400 --)
          case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) bounded=() ;; esac
          trap 'stopped=1; [ -z "$current" ] || kill -TERM "$current" 2>/dev/null || true' TERM
          for selection in "$@"; do
            [ "$stopped" = 0 ] || break
            read -ra selection <<<"$selection"
            if [ "${selection[0]}" = macos_harnesses ]; then
              cd "$repo/crates/app"
              command=(env "CARGO_MANIFEST_DIR=$PWD" "$dispatcher" "${selection[1]}")
            else
              cd "$repo"
              command=(cargo test --locked --no-fail-fast "${flags[@]}" "${selection[@]}")
              if [ "${selection[0]}" = --bins ]; then command=(env ${pictures[@]+"${pictures[@]}"} "${command[@]}"); fi
              if [ "${selection[*]}" = "--test attached_linux" ]; then command=("${attached_display[@]}" "${command[@]}"); fi
            fi
            ${bounded[@]+"${bounded[@]}"} "${command[@]}" >>"$logs/$name.log" 2>&1 &
            current=$!
            [ "$stopped" = 0 ] || kill -TERM "$current" 2>/dev/null || true
            wait "$current" || status=$?
            [ "$stopped" = 0 ] || wait "$current" 2>/dev/null || true
            current=""
          done
          echo "$status $((SECONDS - start))" >"$logs/$name.status"
        }
        run_group race-lab "--lib race_lab::" &
        python3 -I - "$logs/build.json" "$macos_app" >"$logs/targets" <<'PY'
import json, runpy, sys
tests = {m["target"]["name"]: m["executable"] for m in map(json.loads, open(sys.argv[1]))
         if m.get("executable") and "test" in m["target"]["kind"]}
dispatcher = tests.pop("macos_harnesses") if sys.argv[2] == "1" else None
ordinary = tests.keys() - {"attached_linux", "attached_windows", "attached_macos"}
print("--bins", *(f"--test {name}" for name in sorted(ordinary)))
if dispatcher:
    print(dispatcher)
    print(*runpy.run_path("scripts/ci/test-runner.py")["MACOS_APP_CASES"])
PY
        harnesses=()
        {
          read -r targets
          if [ "$macos_app" = 1 ]; then
            read -r dispatcher
            read -ra cases
            for name in "${cases[@]}"; do harnesses+=("macos_harnesses $name"); done
          fi
        } <"$logs/targets"
        if [[ " ${tested[*]} " == *" gpui_platform "* ]]; then
          case "$(uname -s)" in
            Linux) harnesses+=("--test attached_linux") ;;
            MINGW* | MSYS* | CYGWIN*) harnesses+=("--test attached_windows") ;;
            Darwin) harnesses+=("--test attached_macos") ;;
          esac
        fi
        run_group rest "--lib -- --skip race_lab::" "$targets" ${harnesses[@]+"${harnesses[@]}"} "--doc" &
        wait
        failed=0
        for name in "${groups[@]}"; do
          read -r status seconds <"$logs/$name.status"
          echo "==> test group $name: exit $status in ${seconds}s"
          [ -z "${GITHUB_ACTIONS:-}" ] || echo "::group::test group $name"
          cat "$logs/$name.log"
          [ -z "${GITHUB_ACTIONS:-}" ] || echo "::endgroup::"
          [ "$status" = 0 ] || failed=1
        done
        for name in "${groups[@]}"; do
          read -r status seconds <"$logs/$name.status"
          [ "$status" = 0 ] || { echo "test group $name failed with exit $status:" >&2; grep -E '^(test .* FAILED|failures:|    [a-z_:]+$|error)' "$logs/$name.log" >&2 || true; }
        done
        stop_lanes
        trap - EXIT INT TERM
        [ "$failed" = 0 ]
      fi
      ;;
    bundle)
      out="${GPUI_CHECKS_OUT:-$(mktemp -d "${TMPDIR:-/tmp}/check.XXXXXX")}"
      scripts/build/macos.sh --no-framework --out "$out"
      ;;
    attached)
      case "$(uname -s)" in
        Linux) "${attached_display[@]}" cargo test --locked -p gpui_platform --features x11 --test attached_linux ;;
        MINGW* | MSYS* | CYGWIN*) cargo test --locked -p gpui_platform --test attached_windows ;;
        Darwin)
          set_shader_flags gpui_platform
          cargo test --locked -p gpui_platform ${shared_features[@]+"${shared_features[@]}"} ${shader_flags[@]+"${shader_flags[@]}"} --test attached_macos
          ;;
        *) echo "check: no attached harness for $(uname -s)" >&2; exit 64 ;;
      esac
      ;;
    dialogs)
      case "$(uname -s)" in
        Linux) GPUI_ATTACHED_REQUIRE_DISPLAY=1 xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" cargo test --locked -p app --features attached-harness --test refusal_dialog_attached ;;
        MINGW* | MSYS* | CYGWIN*) cargo test --locked -p app --features attached-harness --test refusal_dialog_attached ;;
        Darwin)
          set_shader_flags app
          cargo test --locked -p app ${shared_features[@]+"${shared_features[@]}"} ${shader_flags[@]+"${shader_flags[@]}"} --test macos_harnesses -- quit_question_attached
          ;;
        *) echo "check: no dialogs harness for $(uname -s)" >&2; exit 64 ;;
      esac
      ;;
    apphost)
      case "$(uname -s)" in
        Linux) GPUI_ATTACHED_REQUIRE_DISPLAY=1 xvfb-run -a -s "-screen 0 1280x1024x24 -noreset" cargo test --locked -p app-host --test fake_engine ;;
        MINGW* | MSYS* | CYGWIN*) cargo test --locked -p app-host --test fake_engine ;;
        *) echo "check: the app library runs inside the Linux and Windows engines; apphost runs there" >&2 ;;
      esac
      ;;
    *) echo "check: no step '$step' (${known_steps[*]})" >&2; exit 64 ;;
  esac
done
