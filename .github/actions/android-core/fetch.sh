#!/usr/bin/env bash
set -euo pipefail

core=packages/mobile-core/android/core
copies="repos/$GITHUB_REPOSITORY/actions/artifacts"
stage=$(mktemp -d "$RUNNER_TEMP/android-core.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

listed=$(timeout 20 gh api "$copies?name=$ARTIFACT&per_page=30" --jq '[.artifacts[] | select(.expired | not) | select(.workflow_run.head_branch == "main" and .workflow_run.head_repository_id == .workflow_run.repository_id)] | sort_by(.created_at) | reverse | .[:5][] | "\(.id) \(.workflow_run.id)"')
copy=""
while read -r id run; do
  [[ -n "$run" ]] || continue
  supplier=$(timeout 20 gh api "repos/$GITHUB_REPOSITORY/actions/runs/$run" --jq '"\(.path | split("@")[0]) \(.event)"') || supplier=unknown
  if [[ "$supplier" == ".github/workflows/mobile-core.yml push" ]]; then
    copy=$id
    break
  fi
  echo "Android core: skipped artifact $id from run $run ($supplier)"
done <<< "$listed"
if [[ -z "$copy" ]]; then
  echo "Android core: main has no copy for these sources"
  exit 0
fi

timeout 120 gh api "$copies/$copy/zip" > "$stage/core.zip"
python3 -I -m zipfile -e "$stage/core.zip" "$stage/core"
[[ -d "$stage/core/stamps" ]]
rm -rf "$core"
mkdir -p "$(dirname "$core")"
mv "$stage/core" "$core"
echo "restored=true" >> "$GITHUB_OUTPUT"
echo "Android core: restored main's copy, artifact $copy, in $SECONDS s"
