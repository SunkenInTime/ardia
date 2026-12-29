#!/usr/bin/env bash
set -euo pipefail

usage="usage: restore-windows-feeds.sh <version> <windows-update.feed> [--public-key PEM]  (checks the feed's signature against PEM, by default the pinned scripts/build/windows/windows-update.pem, then puts it on the latest stable release over each live feed whose build is older: windows-update-stable.feed for a stable, and windows-update-nightly.feed for both channels)"
version="${1:?$usage}"
feed="${2:?$usage}"
shift 2
root="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
windows_update_key="$root/scripts/build/windows/windows-update.pem"
while [ $# -gt 0 ]; do
  case "$1" in
    --public-key) windows_update_key="${2:?$usage}"; shift 2 ;;
    *) echo "error: unknown option $1 ($usage)" >&2; exit 64 ;;
  esac
done
. "$root/scripts/lib/releases.sh"
. "$root/scripts/release/windows-feeds.sh"
die() { echo "error: $*" >&2; exit 1; }
channel="$(channel_of "$version")" || exit 1
[ "$(windows_feed_field "$feed" version "$channel")" = "$version" ] || die "$feed isn't $version's signed Windows update feed"
stable_tag="$(latest_stable_tag)" || exit 1
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
restore_windows_feeds "$feed" "$channel"
[ "$windows_feeds_live" = 1 ] || die "not every feed reads back as uploaded: run each put-it-back command above"
[ "$windows_uploads_failed" = 0 ] \
  || echo "note: gh release upload exited with an error, but $stable_tag serves every feed just uploaded, byte for byte"
