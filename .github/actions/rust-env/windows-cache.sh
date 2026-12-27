#!/usr/bin/env bash
set -euo pipefail

if [[ $1 == unpack ]]; then
  rm -f "$RUNNER_TEMP/cargo-cache-restore/zstd"
fi

archive=target/cargo-cache.tar
native_tar="$(cygpath -u "${SYSTEMROOT:-C:/Windows}")/System32/tar.exe"
windows_tar() {
  if [[ ! -x $native_tar ]] || ! "$native_tar" "$@"; then
    tar "$@"
  fi
}

find_copy() {
  copies="repos/$GITHUB_REPOSITORY/actions/artifacts"
  listed=$(timeout 20 gh api "$copies?name=$ARTIFACT&per_page=30" --jq '[.artifacts[] | select(.expired | not) | select(.workflow_run.head_branch == "main" and .workflow_run.head_repository_id == .workflow_run.repository_id)] | sort_by(.created_at) | reverse | .[:5][] | "\(.id) \(.size_in_bytes) \(.workflow_run.id) \(.created_at | fromdate) \(.workflow_run.head_sha)"' | tr -d '\r')
  copy=""
  unread=""
  while read -r id bytes run made sha; do
    [[ -n $run ]] || continue
    supplier=$(timeout 20 gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run" --jq '"\(.path | split("@")[0]) \(.event)"' | tr -d '\r') || { supplier="unknown"; unread=$id; }
    case "$supplier" in
      "$WORKFLOW_PATH push"|"$WORKFLOW_PATH workflow_dispatch")
        copy=$id
        size=$bytes
        created=$made
        commit=$sha
        break ;;
    esac
    echo "Cargo cache copy: skipped artifact $id from run $run ($supplier)"
  done <<< "$listed"
}

if [[ $1 == copy-is-fresh ]]; then
  : "${WORKFLOW_PATH:?}"
  if [[ $GITHUB_EVENT_NAME != push || -z $MATCHED_KEY ]]; then
    echo "Cargo cache copy: uploading, because this is a manual run or no Cargo cache matched"
    exit 1
  fi
  find_copy
  if [[ -n $unread ]]; then
    echo "Cargo cache copy: uploading, because the run that made artifact $unread couldn't be read"
    exit 1
  fi
  if [[ -z $copy ]]; then
    echo "Cargo cache copy: uploading, because main's ${WORKFLOW_PATH##*/} has no $ARTIFACT"
    exit 1
  fi
  age=$(($(date +%s) - created))
  if ((age >= 21600)); then
    echo "Cargo cache copy: uploading, because artifact $copy is $((age / 60)) minutes old"
    exit 1
  fi
  lock=$(git rev-parse --verify -q HEAD:Cargo.lock)
  copied_lock=$(timeout 10 gh api "repos/$GITHUB_REPOSITORY/contents/Cargo.lock?ref=$commit" --jq .sha | tr -d '\r')
  if [[ $copied_lock != "$lock" ]]; then
    echo "Cargo cache copy: uploading, because Cargo.lock changed since artifact $copy"
    exit 1
  fi
  echo "Cargo cache copy: kept artifact $copy, $((age / 60)) minutes old with the same Cargo.lock"
  exit 0
fi

if [[ $1 == fetch ]]; then
  : "${WORKFLOW_PATH:?}"
  base="$GITHUB_WORKSPACE/.cargo-cache-restore"
  mkdir -p "$base"
  stage=$(mktemp -d "$base/stage.XXXXXXXX")
  parts=$(mktemp -d "$RUNNER_TEMP/cargo-copy.XXXXXXXX")
  trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$stage" "$parts"' EXIT
  find_copy
  if [[ -z $copy ]]; then
    echo "Cargo cache copy: main's ${WORKFLOW_PATH##*/} has no $ARTIFACT"
    exit 0
  fi
  url=$(curl -fsS --max-time 20 -o /dev/null -w '%{redirect_url}' -H "Authorization: Bearer $GH_TOKEN" "${GITHUB_API_URL:-https://api.github.com}/$copies/$copy/zip")
  chunk=$((size / 16 + 1))
  pids=()
  for ((part = 0; part < 16; part++)); do
    curl -fsS --retry 2 --connect-timeout 10 --max-time 60 -r "$((part * chunk))-$(((part + 1) * chunk - 1))" -o "$parts/$part" "$url" &
    pids+=($!)
  done
  for part in "${!pids[@]}"; do
    wait "${pids[part]}"
    cat "$parts/$part" >> "$parts/copy.tar.zst"
    rm "$parts/$part"
  done
  "$native_tar" -xf "$(cygpath -m "$parts/copy.tar.zst")" -C "$stage"
  test -d "$stage/target"
  rm -rf "$base/ready"
  mv "$stage" "$base/ready"
  echo "Cargo cache copy: restored main's $ARTIFACT, artifact $copy, in $SECONDS s"
  exit 0
fi

if [[ $1 == unpack && -f $archive.zst ]]; then
  archive+=.zst
fi

ready=""
if [[ $1 == unpack && -d .cargo-cache-restore/ready ]]; then
  ready=".cargo-cache-restore/ready"
elif [[ $1 == unpack && -n ${GITHUB_WORKSPACE:-} && -d $GITHUB_WORKSPACE/.cargo-cache-restore/ready ]]; then
  ready="$GITHUB_WORKSPACE/.cargo-cache-restore/ready"
fi

if [[ -n $ready ]]; then
  stage="$ready"
  trap 'rm -rf "$stage"; rmdir "$(dirname "$stage")" 2>/dev/null || true' EXIT
elif [[ $1 == unpack && ! -f $archive ]]; then
  if [[ -f target/fingerprints.tar ]]; then
    windows_tar -xf target/fingerprints.tar
    rm target/fingerprints.tar
  fi
  exit 0
elif [[ $1 == unpack ]]; then
  stage=$(mktemp -d ./.cargo-cache.XXXXXXXX)
  trap 'rm -rf "$stage"' EXIT
  if [[ $archive == *.zst ]]; then
    if [[ ! -x $native_tar ]] || ! "$native_tar" -xf "$archive" -C "$stage"; then
      zstd.exe -dq "$archive" -o "${archive%.zst}"
      windows_tar -xf "${archive%.zst}" -C "$stage"
      rm "${archive%.zst}"
    fi
  else
    windows_tar -xf "$archive" -C "$stage"
  fi
  rm "$archive"
  rmdir target 2>/dev/null || true
else
  stage=$(mktemp -d "$RUNNER_TEMP/cargo-cache.XXXXXXXX")
fi

while IFS= read -r path; do
  path=${path%$'\r'}
  case "$path" in
    "") continue ;;
    target) dest=target ;;
    \~/.cargo/registry/index|\~/.cargo/registry/cache|\~/.cargo/git/db)
      path=${path#\~/}
      dest="$HOME/$path" ;;
    *) echo "::error::Unsupported Windows Cargo cache path: $path"; exit 1 ;;
  esac
  if [[ $1 == pack ]]; then
    [[ -d $dest ]] || continue
    mkdir -p "$stage/$(dirname "$path")"
    mv "$dest" "$stage/$path"
  elif [[ -d $stage/$path ]]; then
    if [[ -d $dest ]] && ! rmdir "$dest" 2>/dev/null; then
      cp -a "$stage/$path/." "$dest/"
    else
      mkdir -p "$(dirname "$dest")"
      mv "$stage/$path" "$dest"
    fi
  fi
done <<< "$CACHE_PATHS"

if [[ $1 == pack ]]; then
  mkdir -p target
  if command -v zstd.exe >/dev/null; then
    packed="$archive.zst"
    if [[ ! -x $native_tar ]] || ! ("$native_tar" --format=pax -cf - -C "$stage" . | zstd.exe -T0 -1 --long=27 -q > "$archive.zst"); then
      tar --format=pax -cf - -C "$stage" . | zstd.exe -T0 -1 --long=27 -q > "$archive.zst"
    fi
  else
    packed="$archive"
    windows_tar --format=pax -cf "$archive" -C "$stage" .
  fi
  python_cmd=$(command -v python || command -v python3 || echo python3)
  timeout 15 "$python_cmd" -I "$(dirname "${BASH_SOURCE[0]}")/windows-cache-stats.py" "$stage" "$packed" 5 || true
fi
