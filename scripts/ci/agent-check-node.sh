#!/usr/bin/env bash
set -euo pipefail
command_line=${AGENT_COMMAND:-}

needs_node() {
  local words word package folder root packages=() i
  [[ "$command_line" =~ ^[A-Za-z0-9\ _./:=,+@-]+$ ]] || return 0
  read -r -a words <<<"$command_line"
  i=0
  if [[ "${words[0]}" == env ]]; then i=1; fi
  while ((i < ${#words[@]})) && [[ "${words[$i]}" =~ ^[A-Z_][A-Z0-9_]*= ]]; do i=$((i + 1)); done
  [[ "${words[$i]:-}" == cargo ]] || return 0
  case "${words[$((i + 1))]:-}" in
    fmt | check | clippy | build | tree | metadata) return 1 ;;
    test) ;;
    *) return 0 ;;
  esac
  for ((i += 2; i < ${#words[@]}; i++)); do
    word=${words[$i]}
    case "$word" in
      --) break ;;
      -p | --package) i=$((i + 1)); packages+=("${words[$i]:-}") ;;
      -p* | --package=* | --workspace | --all | --manifest-path*) return 0 ;;
    esac
  done
  ((${#packages[@]} > 0)) || return 0
  for package in "${packages[@]}"; do
    folder=""
    for root in crates third_party/gpui; do
      if [[ -n "$package" && -f "$root/$package/Cargo.toml" ]]; then folder=$root/$package; fi
    done
    [[ -n "$folder" ]] || return 0
    if grep -rqE '"([^" ]*/)?(node|npm|npx|pnpm|ast-grep)"|\.(mjs|cjs)"' "$folder"; then return 0; fi
  done
  return 1
}

if needs_node; then echo "needed=true"; else echo "needed=false"; fi
