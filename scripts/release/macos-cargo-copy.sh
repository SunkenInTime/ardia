#!/usr/bin/env bash
set -euo pipefail

: "${ARTIFACT:?}"
workflow=.github/workflows/release.yml
copies="repos/$GITHUB_REPOSITORY/actions/artifacts"
folders=(.cargo/registry/index .cargo/registry/cache .cargo/git/db .gpui-target)

say() { echo "Cargo cache copy: $*"; }

limit() {
  if command -v timeout >/dev/null; then timeout "$@"; else perl -e 'alarm shift; exec @ARGV' "$@"; fi
}

find_copy() {
  local listed id bytes run made sha supplier
  listed=$(limit 20 gh api "$copies?name=$ARTIFACT&per_page=30" --jq '[.artifacts[] | select(.expired | not) | select(.workflow_run.head_branch == "main" and .workflow_run.head_repository_id == .workflow_run.repository_id)] | sort_by(.created_at) | reverse | .[:5][] | "\(.id) \(.size_in_bytes) \(.workflow_run.id) \(.created_at | fromdate) \(.workflow_run.head_sha)"') || return 1
  copy=""
  unread=""
  while read -r id bytes run made sha; do
    [[ -n $run ]] || continue
    supplier=$(limit 20 gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run" --jq '"\(.path | split("@")[0]) \(.event)"') || { supplier=unknown; unread=$id; }
    case "$supplier" in
      "$workflow push"|"$workflow workflow_dispatch")
        copy=$id
        size=$bytes
        created=$made
        commit=$sha
        break ;;
    esac
    say "skipped artifact $id from run $run ($supplier)"
  done <<< "$listed"
}

copy_is_fresh() {
  if [[ -z ${MATCHED_KEY:-} ]]; then
    say "uploading, because no Cargo cache matched"
    return 1
  fi
  find_copy || { say "uploading, because main's copies couldn't be listed"; return 1; }
  if [[ -n $unread ]]; then
    say "uploading, because the run that made artifact $unread couldn't be read"
    return 1
  fi
  if [[ -z $copy ]]; then
    say "uploading, because main has no $ARTIFACT"
    return 1
  fi
  local age lock copied_lock
  age=$(($(date +%s) - created))
  if ((age >= 21600)); then
    say "uploading, because artifact $copy is $((age / 60)) minutes old"
    return 1
  fi
  lock=$(git -C "$GPUI_TREE" rev-parse --verify -q HEAD:Cargo.lock) || lock=""
  copied_lock=$(limit 20 gh api "repos/$GITHUB_REPOSITORY/contents/Cargo.lock?ref=$commit" --jq .sha) || copied_lock=""
  if [[ -z $lock || $copied_lock != "$lock" ]]; then
    say "uploading, because Cargo.lock changed since artifact $copy or couldn't be read"
    return 1
  fi
  say "kept artifact $copy, $((age / 60)) minutes old with the same Cargo.lock"
}

fetch() {
  local url chunk part strays folder from to
  work=$(mktemp -d "$RUNNER_TEMP/macos-cargo-fetch.XXXXXXXX")
  trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
  find_copy
  if [[ -z $copy ]]; then
    say "main has no $ARTIFACT"
    return
  fi
  url=$(curl -fsS --max-time 20 -o /dev/null -w '%{redirect_url}' -H "Authorization: Bearer $GH_TOKEN" "${GITHUB_API_URL:-https://api.github.com}/$copies/$copy/zip")
  chunk=$((size / 16 + 1))
  pids=()
  for ((part = 0; part < 16; part++)); do
    curl -fsS --retry 2 --connect-timeout 10 --max-time 60 -r "$((part * chunk))-$(((part + 1) * chunk - 1))" -o "$work/$part" "$url" &
    pids+=($!)
  done
  for part in "${!pids[@]}"; do
    wait "${pids[part]}"
    cat "$work/$part" >> "$work/copy.zip"
    rm "$work/$part"
  done
  mkdir "$work/stage"
  unzip -p "$work/copy.zip" "$ARTIFACT" | zstd -dcq | tar -xf - -C "$work/stage"
  strays=$(cd "$work/stage" && find . \( -path './.gpui-target/*' -o -path './.cargo/registry/index/*' -o -path './.cargo/registry/cache/*' -o -path './.cargo/git/db/*' \) -prune -o ! -type d -print)
  if [[ -n $strays || ! -d $work/stage/.gpui-target ]]; then
    say "artifact $copy holds something other than a Cargo cache"
    return 1
  fi
  for folder in "${folders[@]}"; do
    from="$work/stage/$folder"
    [[ -d $from ]] || continue
    if [[ $folder == .gpui-target ]]; then to=$GPUI_TARGET_DIR; else to="$HOME/$folder"; fi
    rm -rf "$to"
    mkdir -p "$(dirname "$to")"
    mv "$from" "$to"
  done
  echo "restored=true" >> "$GITHUB_OUTPUT"
  say "restored main's $ARTIFACT, artifact $copy, in $SECONDS s"
}

pack() {
  local folder out="$RUNNER_TEMP/macos-cargo-copy"
  members=(-C "$(dirname "$GPUI_TARGET_DIR")" .gpui-target)
  cargo_members=()
  for folder in "${folders[@]:0:3}"; do
    [[ ! -d $HOME/$folder ]] || cargo_members+=("$folder")
  done
  if [[ ${#cargo_members[@]} -gt 0 ]]; then
    members+=(-C "$HOME" "${cargo_members[@]}")
  fi
  mkdir -p "$out"
  COPYFILE_DISABLE=1 tar --format=pax -cf - "${members[@]}" | zstd -T0 -1 -qf -o "$out/$ARTIFACT"
}

case "${1:-}" in
  fetch) fetch ;;
  pack) pack ;;
  copy-is-fresh) copy_is_fresh ;;
  *) echo "usage: $0 fetch|pack|copy-is-fresh" >&2; exit 2 ;;
esac
