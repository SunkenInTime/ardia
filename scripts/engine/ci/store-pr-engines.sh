#!/usr/bin/env bash
# Engine store's trusted half. For one pull request run attempt it downloads the sealed engine artifacts from this repo,
# checks the zip and meta.json under limits (unpack_artifact.py; meta.json must name this pull request, head and
# attempt), decrypts each file and checks its size and SHA-256, and uploads it to the private engines repo as an asset
# of the pr-<n> prerelease named <platform>-<head:12>-<run>-<attempt>-<file>. An asset already there under that name is
# reused when its size matches (a retried store) and refused otherwise. Only then, if the pull request still has that
# head, it uploads the immutable manifest-<platform>-<run>-<attempt>.json naming those assets; downloaders take the
# newest manifest by run and attempt, so nothing is ever replaced in place. It deletes only the Actions artifacts it
# stored; another attempt's are left to that attempt's store and the one-day retention. Nothing from the pull request is executed: its bytes are only parsed by unpack_artifact.py, decrypted by
# age and copied.
#
#   store-pr-engines.sh --run <id> --attempt <run>-<attempt> --pr <n> --head <sha> --engines <owner/repo> --work <dir>
#
# GH_TOKEN reads and deletes this repo's artifacts; ENGINES_TOKEN (a GitHub App installation token limited to the
# engines repo's contents) writes the release; AGE_IDENTITY decrypts.
set -euo pipefail
run="" attempt="" pr="" head="" engines="" work=""
while [ $# -gt 0 ]; do
  case "$1" in
    --run) run=$2; shift 2 ;;
    --attempt) attempt=$2; shift 2 ;;
    --pr) pr=$2; shift 2 ;;
    --head) head=$2; shift 2 ;;
    --engines) engines=$2; shift 2 ;;
    --work) work=$2; shift 2 ;;
    -h | --help) awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"; exit 0 ;;
    *) echo "store-pr-engines: unknown argument $1" >&2; exit 64 ;;
  esac
done
[[ "$run" =~ ^[0-9]+$ && "$attempt" =~ ^[0-9]+-[0-9]+$ && "${attempt%%-*}" == "$run" && "$pr" =~ ^[0-9]+$ &&
   "$head" =~ ^[0-9a-f]{40}$ && "$engines" =~ ^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$ ]] ||
  { echo "store-pr-engines: bad --run, --attempt, --pr, --head or --engines" >&2; exit 64; }
run_attempt=${attempt#*-}
here=$(cd "$(dirname "$0")" && pwd)
repo=${GITHUB_REPOSITORY:?}
max_bytes=$((1536 * 1024 * 1024))
asset_limit=$((2 * 1024 * 1024 * 1024 - 1))
: "${ENGINES_TOKEN:?}" "${AGE_IDENTITY:?}" "${GH_TOKEN:?}"
gh_retry_read() { python3 -I "$here/gh_retry.py" read -- "$@"; }
gh_retry_write() { python3 -I "$here/gh_retry.py" write -- "$@"; }
engines_gh_read() { GH_TOKEN=$ENGINES_TOKEN gh_retry_read gh "$@"; }
engines_gh_write() { GH_TOKEN=$ENGINES_TOKEN gh_retry_write gh "$@"; }
identity="" budget_file=""
trap 'rm -f ${identity:+"$identity"} ${budget_file:+"$budget_file"}' EXIT
if [ -z "${GH_RETRY_BUDGET_FILE:-}" ]; then
  budget_file=$(mktemp)
  printf '%s\n' "${GH_RETRY_BUDGET_SECONDS:-600}" >"$budget_file"
  export GH_RETRY_BUDGET_FILE=$budget_file
fi
rm -rf "$work" && mkdir -p "$work"
echo '[]' >"$work/stored.json"
tag="pr-$pr"

gh_retry_read gh api --paginate "repos/$repo/actions/runs/$run/artifacts?per_page=100" \
  --jq '.artifacts[] | select(.expired == false) | select(.name | test("^engine-(linux-x64|win-x64|mac-arm64)$")) | "\(.id) \(.name) \(.size_in_bytes)"' |
  sort -k1,1nr >"$work/artifacts.txt"

if [ ! -s "$work/artifacts.txt" ]; then
  echo "no engine artifacts in run $run"
  exit 0
fi

command -v age >/dev/null || sudo apt-get install -y -qq age >/dev/null
identity=$(mktemp)
printf '%s\n' "$AGE_IDENTITY" >"$identity"

engines_gh_read release view "$tag" -R "$engines" >/dev/null 2>&1 ||
  engines_gh_write release create "$tag" -R "$engines" --prerelease --latest=false --title "Pull request #$pr" \
    --notes "Engines Engine CI built for $repo#$pr. Vouched contributors and maintainers download them with scripts/engine/fetch-ci-engine.sh." >/dev/null

existing_assets() {
  engines_gh_read release view "$tag" -R "$engines" --json assets --jq '.assets[] | "\(.name)\t\(.size)"'
}

declare -A done_platform=()
stored_ids=()
while read -r id name size; do
  platform=${name#engine-}
  [ -z "${done_platform[$platform]:-}" ] || continue
  [ "$size" -le "$max_bytes" ] || { echo "skip $name ($id): $size bytes" >&2; continue; }
  dest="$work/$platform-$id"
  prefix="$platform-${head:0:12}-$attempt"
  mkdir -p "$dest/sealed" "$dest/open"
  python3 -I "$here/gh_retry.py" curl-read --output "$dest/artifact.zip" -- -L --proto =https --max-filesize "$max_bytes" \
    -H "Authorization: Bearer $GH_TOKEN" "https://api.github.com/repos/$repo/actions/artifacts/$id/zip"
  if ! python3 -I "$here/unpack_artifact.py" --zip "$dest/artifact.zip" --into "$dest/sealed" --max-bytes "$max_bytes" \
    --expect-pr "$pr" --expect-head "$head" --expect-attempt "$run_attempt" --expect-platform "$platform" >"$dest/files.tsv"; then
    echo "skip $name ($id): not this attempt's, or not well formed" >&2
    rm -rf "$dest"
    continue
  fi
  while IFS=$'\t' read -r file sha bytes; do
    age -d -i "$identity" -o "$dest/open/$prefix-$file" "$dest/sealed/$file.age"
    [ "$(wc -c <"$dest/open/$prefix-$file" | tr -d ' ')" = "$bytes" ] || { echo "$file: size differs from meta.json" >&2; exit 1; }
    [ "$bytes" -le "$asset_limit" ] || { echo "$file: over GitHub's 2 GiB asset limit" >&2; exit 1; }
    [ "$(sha256sum "$dest/open/$prefix-$file" | awk '{ print $1 }')" = "$sha" ] || { echo "$file: SHA-256 differs from meta.json" >&2; exit 1; }
  done <"$dest/files.tsv"
  existing_assets >"$dest/existing.tsv"
  while IFS=$'\t' read -r file _ bytes; do
    asset="$prefix-$file"
    have=$(awk -F'\t' -v n="$asset" '$1 == n { print $2 }' "$dest/existing.tsv")
    if [ -z "$have" ]; then
      engines_gh_write release upload "$tag" -R "$engines" "$dest/open/$asset" >/dev/null
    elif [ "$have" != "$bytes" ]; then
      echo "$asset is already in $engines with another size" >&2
      exit 1
    fi
  done <"$dest/files.tsv"
  manifest="manifest-$platform-$attempt.json"
  python3 -I "$here/unpack_artifact.py" --pointer --files "$dest/files.tsv" --meta "$dest/sealed/meta.json" \
    --pr "$pr" --head "$head" --attempt "$attempt" --platform "$platform" --prefix "$prefix" >"$dest/$manifest"
  live_head=$(gh_retry_read gh api "repos/$repo/pulls/$pr" --jq .head.sha)
  if [ "$live_head" = "$head" ]; then
    if ! awk -F'\t' -v n="$manifest" '$1 == n { found = 1 } END { exit !found }' "$dest/existing.tsv"; then
      engines_gh_write release upload "$tag" -R "$engines" "$dest/$manifest" >/dev/null
    fi
    python3 -I -c 'import json,sys; p=sys.argv[1]; s=json.load(open(p)); s.append({"platform":sys.argv[2],"head":sys.argv[3]}); json.dump(s,open(p,"w"))' \
      "$work/stored.json" "$platform" "$head"
  else
    echo "no manifest for $platform: the pull request moved on to $live_head" >&2
  fi
  done_platform[$platform]=1
  stored_ids+=("$id")
  rm -rf "$dest/open" "$dest/sealed" "$dest/artifact.zip"
done <"$work/artifacts.txt"
for id in "${stored_ids[@]}"; do
  gh_retry_write gh api -X DELETE "repos/$repo/actions/artifacts/$id" >/dev/null || echo "couldn't delete artifact $id" >&2
done
