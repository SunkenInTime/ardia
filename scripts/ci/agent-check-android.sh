#!/usr/bin/env bash
set -euo pipefail
core=packages/mobile-core/android/core

names_android() {
  local queue=("${AGENT_COMMAND:-}") seen=" " text word folder file
  while ((${#queue[@]})) && ((${#seen} < 4096)); do
    text=${queue[0]}
    queue=("${queue[@]:1}")
    if [[ "$text" =~ build-android-core\.sh|film-android|apps/android|gradlew ]]; then return 0; fi
    for word in $(LC_ALL=C grep -oE '[A-Za-z0-9_./-]+\.sh' <<<"$text" | sort -u); do
      for folder in . $(LC_ALL=C grep -oE '(^|[^A-Za-z0-9_./-])cd +[A-Za-z0-9_./-]+' <<<"$text" | sed -E 's/.*cd +//' | sort -u); do
        file=$folder/$word
        if [[ "$seen" == *" $file "* || ! -f "$file" ]]; then continue; fi
        seen+="$file "
        queue+=("$(<"$file")")
      done
    done
  done
  return 1
}

case "${1:-}" in
  plan)
    if names_android && hash=$(python3 -I "$(dirname "$0")/mobile-lock-hash.py" --lock Cargo.lock --manifest Cargo.toml --toolchain rust-toolchain.toml); then
      echo "needed=true"
      echo "lock_hash=$hash"
    else
      echo "needed=false"
    fi
    ;;
  verify)
    echo "ARDIA_MOBILE_PROFILE=mobile-ci" >> "$GITHUB_ENV"
    if [[ ! -d "$core" ]]; then
      echo "No finished Android core for these sources, so the command builds it"
    elif ! env -u ARDIA_MOBILE_PREBUILT scripts/mobile/build-android-core.sh --check --abi arm64-v8a,x86_64 --host; then
      rm -rf "$core"
      echo "::warning::The restored Android core doesn't match the sources, so it was removed and the command builds it"
    fi
    ;;
  *) echo "usage: agent-check-android.sh plan|verify" >&2; exit 64 ;;
esac
