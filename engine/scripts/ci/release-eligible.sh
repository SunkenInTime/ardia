#!/usr/bin/env bash
# Refuses an engine a release mustn't ship: one adopted from a pull request's CI build (fetch-ci-engine.sh --install),
# one whose recorded release isn't the row the engine table pins for its key, or one with no recorded release.
#
#   release-eligible.sh --dir <engine dir> [--key <engine key> --table <*.tsv>]
#
# <engine dir> is the folder holding the framework and its engine-match (or .complete) record. With --table, the release
# named there must be the table's row for <key>: only main's publishers (scripts/publish-engine.sh, Engine CI's main
# jobs) add rows, and a pull request's engine lives only in the private engines repo under ci-pr-* versions.
set -euo pipefail
dir="" key="" table=""
while [ $# -gt 0 ]; do
  case "$1" in
    --dir) dir=$2; shift 2 ;;
    --key) key=$2; shift 2 ;;
    --table) table=$2; shift 2 ;;
    -h | --help) awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"; exit 0 ;;
    *) echo "release-eligible: unknown argument $1" >&2; exit 64 ;;
  esac
done
[ -d "$dir" ] || { echo "release-eligible: --dir must be the engine's folder" >&2; exit 64; }
[ -z "$table" ] || { [ -f "$table" ] && [ -n "$key" ]; } || { echo "release-eligible: --table needs --key and an existing table" >&2; exit 64; }
fail() { echo "::error::the engine in $dir isn't release-eligible: $*" >&2; exit 1; }

[ ! -e "$dir/adopted" ] || fail "it was adopted from $(cat "$dir/adopted"), a development build"
version=""
[ ! -f "$dir/engine-match" ] || version=$(sed -n '1s/^.* version=\([^ ]*\).*$/\1/p' "$dir/engine-match")
[ -n "$version" ] || [ ! -f "$dir/.complete" ] || version=$(awk '{ print $2; exit }' "$dir/.complete")
[ -n "$version" ] || fail "it records no release"
case "$version" in ci-*) fail "its version $version is a CI development build" ;; esac
if [ -n "$table" ]; then
  pinned=$(awk -F '\t' -v k="$key" '$1 == k { print $2; exit }' "$table")
  [ -n "$pinned" ] || fail "$table has no row for ${key:0:12}"
  [ "$version" = "$pinned" ] || fail "it came from $version, but $table pins $pinned for ${key:0:12}"
fi
echo "release-eligible: ${version}"
