ardia_mark_disposable() {
  local real marker
  real=$(cd "$1" 2>/dev/null && pwd -P) || return 0
  case "${real%/*}" in
    "$(cd "$HOME/ardia/target" 2>/dev/null && pwd -P)") [[ "${real##*/}" == agent-run-* ]] || return 0 ;;
    "$(cd "$HOME/ardia-remote/target" 2>/dev/null && pwd -P)") [[ "${real##*/}" != .* ]] || return 0 ;;
    *) return 0 ;;
  esac
  [[ -n "$(ls -A "$real")" ]] || return 0
  [[ ! -e "$real/.warm-main.json" ]] || grep -qs '"seededFrom"' "$real/.warm-main.json" || return 0
  marker=$real/.ardia-disposable
  rm -f "$marker" 2>/dev/null
  (set -C && printf '%s\n%s\n' "$real" "$(stat -c %d:%i "$real" 2>/dev/null || stat -f %d:%i "$real")" >"$marker") 2>/dev/null
  return 0
}

ardia_warm_seed() {
  local wrapper_forced=${RUSTC_WRAPPER+set} top target profile root lib
  [[ ${AC_LOCKED_WRAPPER_AUTO:-} == 1 ]] && wrapper_forced=""
  [[ ${ARDIA_WARM_SEED:-1} == 0 ]] && return 0
  command -v node >/dev/null 2>&1 || return 0
  top=$(git rev-parse --show-toplevel 2>/dev/null) || return 0
  lib="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
  if [[ -f "$top/pnpm-lock.yaml" ]] && { [[ ! -e "$top/node_modules" && ! -L "$top/node_modules" ]] || grep -qs '"state": "linking"' "$top/node_modules/.ardia-linked-deps.json"; }; then
    node "$lib/worktree-deps.mjs" --if-missing "$top" >&2 || true
  fi
  [[ -f "$top/Cargo.toml" ]] || return 0
  target=${1:-${CARGO_TARGET_DIR:-$top/target}}
  profile=${ARDIA_WARM_PROFILE:-test}
  root=${ARDIA_WARM_ROOT:-$HOME/ardia/target/warm-main}
  if [[ -f "$root/$profile/.warm-main.json" ]] && [[ ! -e "$target" || -z "$(ls -A "$target" 2>/dev/null)" ]]; then
    node "$lib/../dev/agent/warm-main" --seed "$target" --profile "$profile" --worktree "$top" --quiet || true
  fi
  if [[ -z "$wrapper_forced" && -f "$target/.warm-main.json" ]]; then
    export RUSTC_WRAPPER=""
    unset AC_LOCKED_WRAPPER_AUTO
  fi
  return 0
}

ardia_tidy_target() {
  local lib target warm stamp said status=0
  [[ -z "${CI:-}" && ${ARDIA_TIDY_TARGET:-1} != 0 && "$(uname -s)" == Darwin ]] || return 0
  command -v node >/dev/null 2>&1 || return 0
  target=${CARGO_TARGET_DIR:-$(git rev-parse --show-toplevel 2>/dev/null)/target}
  target=$(cd "$target" 2>/dev/null && pwd -P) || return 0
  warm=$(cd "${ARDIA_WARM_ROOT:-$HOME/ardia/target/warm-main}" 2>/dev/null && pwd -P) || warm=""
  [[ "${target##*/}" != agent-run-* ]] || return 0
  [[ -z "$warm" || "$target/" != "$warm/"* ]] || return 0
  stamp=$target/.ardia-tidied
  [[ -e "$target/CACHEDIR.TAG" || -e "$target/.rustc_info.json" ]] || return 0
  find "$stamp" -maxdepth 0 ! -type d -mmin +1439 -delete 2>/dev/null
  (set -C && : >"$stamp") 2>/dev/null || return 0
  lib="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
  said=$(node "$lib/../dev/agent/build-folders" --tidy "$target" 2>&1 >/dev/null) || status=$?
  if [[ $status == 75 ]]; then /usr/bin/touch -h -A -230000 "$stamp" 2>/dev/null || true
  elif [[ -n "$said" ]]; then printf '%s\n' "$said" >&2; fi
  return 0
}

ardia_warm_prepare() {
  ardia_warm_seed "$@"
  ardia_mark_disposable "${1:-${CARGO_TARGET_DIR:-}}"
}
