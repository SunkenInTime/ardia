#!/usr/bin/env bash
set -euo pipefail

usage="usage: scripts/release/promote-source.sh <values out>  (checks that FROM_RUN is a passing release.yml dry run of VERSION whose release commit is GITHUB_SHA or one before it, and writes that commit as tag_sha)"
out="${1:?$usage}"
fail() { echo "::error::$*"; exit 1; }
: "${FROM_RUN:?$usage}" "${VERSION:?$usage}" "${GITHUB_REPOSITORY:?$usage}" "${GITHUB_SHA:?$usage}"

[ "${DRY_RUN:-}" = false ] || fail "from_run only promotes a dry run to a real release: dispatch with dry_run=false"
[[ "$FROM_RUN" =~ ^[0-9]+$ ]] || fail "from_run must be a numeric workflow run ID, got '$FROM_RUN'"

run_info=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$FROM_RUN" \
  --jq '[.path, .event, .status, .conclusion, .head_sha, .head_repository.full_name, .head_branch, .display_title] | map(. // "" | tostring) | join("\u001f")' 2>&1) \
  || fail "couldn't read source run $FROM_RUN: $run_info"
IFS=$'\x1f' read -r run_path run_event run_status run_conclusion run_sha run_repo run_branch run_title <<<"$run_info"
[ "$run_path" = ".github/workflows/release.yml" ] || fail "source run $FROM_RUN is $run_path, not .github/workflows/release.yml"
[ "$run_event" = workflow_dispatch ] || fail "source run $FROM_RUN started from $run_event, not workflow_dispatch"
[ "$run_status" = completed ] && [ "$run_conclusion" = success ] || fail "source run $FROM_RUN ended $run_status/$run_conclusion, not completed/success"
[ "$run_repo" = "$GITHUB_REPOSITORY" ] || fail "source run $FROM_RUN ran in $run_repo, not $GITHUB_REPOSITORY"
[ "$run_branch" = main ] || fail "source run $FROM_RUN did not run on main"
[ "$run_title" = "Release $VERSION (dry run)" ] || fail "source run $FROM_RUN is '$run_title', not a dry run"
[[ "$run_sha" =~ ^[0-9a-f]{40}$ ]] || fail "source run $FROM_RUN has no commit SHA: '$run_sha'"

artifacts=$(gh api --paginate "repos/$GITHUB_REPOSITORY/actions/runs/$FROM_RUN/artifacts?per_page=100" \
  --jq '.artifacts[] | select(.expired == false or (.name | startswith("release-source-"))) | .name' 2>&1) \
  || fail "couldn't list artifacts of source run $FROM_RUN: $artifacts"
recorded=$(sed -n 's/^release-source-//p' <<<"$artifacts" | sort -u)
source_sha="${recorded:-$run_sha}"
[[ "$source_sha" =~ ^[0-9a-f]{40}$ ]] || fail "source run $FROM_RUN didn't record one release commit: '$source_sha'"

if [ "$source_sha" != "$GITHUB_SHA" ]; then
  ancestry=$(gh api "repos/$GITHUB_REPOSITORY/compare/$source_sha...$GITHUB_SHA" --jq '.status' 2>&1) \
    || fail "couldn't compare source run $FROM_RUN's commit $source_sha with $GITHUB_SHA: $ancestry"
  [ "$ancestry" = ahead ] || fail "source run $FROM_RUN built $source_sha, which isn't this commit $GITHUB_SHA or one before it ($ancestry)"
fi
version_env=$(gh api -H "Accept: application/vnd.github.raw" "repos/$GITHUB_REPOSITORY/contents/version.env?ref=$source_sha" 2>&1) \
  || fail "couldn't read version.env at source run $FROM_RUN's commit $source_sha: $version_env"
built_version=$(sed -n 's/^ARDIA_VERSION="\{0,1\}\([^"]*\)"\{0,1\}$/\1/p' <<<"$version_env")
[ "$built_version" = "$VERSION" ] || fail "source run $FROM_RUN's commit $source_sha has ARDIA_VERSION '$built_version' in version.env, not $VERSION"

jobs=$(gh api --paginate "repos/$GITHUB_REPOSITORY/actions/runs/$FROM_RUN/jobs?per_page=100" \
  --jq '.jobs[] | "\(.name)\t\(.conclusion)"' 2>&1) \
  || fail "couldn't list jobs of source run $FROM_RUN: $jobs"
has_artifact() { grep -Fxq "$1" <<<"$artifacts"; }
job_passed() { grep -Fxq "$1"$'\t'success <<<"$jobs"; }
job_skipped() { grep -Fxq "$1"$'\t'skipped <<<"$jobs"; }
for required in macos-arm64 macos-x64 linux-x64 linux-arm64 windows; do
  has_artifact "$required" || fail "source run $FROM_RUN lacks an unexpired $required artifact"
done
job_passed publish || fail "source run $FROM_RUN's publish job didn't pass"
if ! job_passed perf-gate; then
  if [ "${SKIP_PERF:-false}" = true ] && job_skipped perf-gate; then
    echo "Performance gate waived on source run $FROM_RUN (skip_perf=true)"
  else
    fail "source run $FROM_RUN's perf-gate job didn't pass"
  fi
fi
echo "tag_sha=$source_sha" > "$out"
echo "Promoting dry run $FROM_RUN, built from $source_sha as $VERSION"
