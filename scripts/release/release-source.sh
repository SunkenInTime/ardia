#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/release/release-source.sh <values out>  (picks the commit a release.yml run releases: COMMIT, the one dry run FROM_RUN built, or GITHUB_SHA; appends source_sha, and tag_sha for FROM_RUN)"
out="${1:?$usage}"
fail() { echo "::error::$*"; exit 1; }
: "${GITHUB_SHA:?$usage}"
commit="${COMMIT:-}"
from_run="${FROM_RUN:-}"

[ -z "$commit" ] || [ -z "$from_run" ] || fail "commit and from_run can't be combined: from_run already releases the commit its dry run built"
source_sha="$GITHUB_SHA"
workflows=(.github/workflows/release.yml)
if [ -n "$from_run" ]; then
  promoted=$(mktemp)
  trap 'rm -f "$promoted"' EXIT
  scripts/release/promote-source.sh "$promoted"
  source_sha=$(sed -n 's/^tag_sha=//p' "$promoted")
  cat "$promoted" >> "$out"
else
  workflows+=(.github/workflows/_os-macos.yml .github/workflows/_os-linux.yml .github/workflows/_os-windows.yml)
  if [ -n "$commit" ]; then
    [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || fail "commit must be a full 40-character lowercase commit SHA"
    if [ "$(git cat-file -t "$commit" 2>/dev/null)" != commit ] || ! git merge-base --is-ancestor "$commit" "$GITHUB_SHA"; then
      fail "commit $commit isn't on main at or before $GITHUB_SHA"
    fi
    source_sha="$commit"
  fi
fi

if [ "$source_sha" != "$GITHUB_SHA" ]; then
  called=$(git grep -hoE '(\.github/actions|crates|engine|packaging|scripts)/[A-Za-z0-9_./-]+' "$GITHUB_SHA" -- "${workflows[@]}" | sort -u)
  missing=""
  while IFS= read -r path; do
    [ "$path" != scripts/release/release-source.sh ] || continue
    if git cat-file -e "$GITHUB_SHA:$path" 2>/dev/null && ! git cat-file -e "$source_sha:$path" 2>/dev/null; then missing+=" $path"; fi
  done <<<"$called"
  [ -z "$missing" ] || fail "this run's workflows come from $GITHUB_SHA and call files $source_sha doesn't have:$missing. Release a newer commit"
  changed=$(git diff --name-only "$source_sha" "$GITHUB_SHA" -- "${workflows[@]}" | paste -sd ' ' -)
  [ -z "$changed" ] || echo "::warning::this run uses $GITHUB_SHA's version of workflows that changed since $source_sha: $changed"
fi
echo "source_sha=$source_sha" >> "$out"
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "- Release commit: $source_sha" >> "$GITHUB_STEP_SUMMARY"
echo "Releasing $source_sha"
