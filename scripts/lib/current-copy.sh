refuse_old_copy() {
  [ -z "${CI:-}" ] || return 0
  local file top relative own newest history
  file="$(cd "$(dirname "$1")" 2>/dev/null && pwd -P)/$(basename "$1")"
  top="$(unset SDKROOT DEVELOPER_DIR TOOLCHAINS; git -C "$(dirname "$file")" rev-parse --show-toplevel 2>/dev/null)" || return 0
  top="$(cd "$top" && pwd -P)"
  relative="${file#"$top"/}"
  case "$(unset SDKROOT DEVELOPER_DIR TOOLCHAINS; git -C "$top" symbolic-ref --short -q HEAD 2>/dev/null)" in release/*) return 0 ;; esac
  newest="$(unset SDKROOT DEVELOPER_DIR TOOLCHAINS; git -C "$top" rev-parse -q --verify "refs/remotes/origin/main:$relative" 2>/dev/null)" || return 0
  own="$(unset SDKROOT DEVELOPER_DIR TOOLCHAINS; git -C "$top" hash-object -- "$file" 2>/dev/null)" || return 0
  [ "$own" != "$newest" ] || return 0
  history="$(unset SDKROOT DEVELOPER_DIR TOOLCHAINS; git -C "$top" log --full-history -m --format= --raw --no-abbrev --no-renames refs/remotes/origin/main -- "$relative" 2>/dev/null)" || return 0
  case "$history" in
    *" $own "*)
      echo "$relative: this is an old copy; origin/main has a newer one, and an old copy misses the rules added since (cargo slots, the CI fallback, push records). Run \`git -C $top merge origin/main\` (or rebase on it) first. A copy you have edited on this branch, or one on a release/ branch, still runs." >&2
      exit 65
      ;;
  esac
}
