#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: [ARDIA_ARCH=arm64|x86_64] feed.sh <version> [--before-publish] [app]}"
shift
before=0
if [ "${1:-}" = "--before-publish" ]; then before=1; shift; fi
root="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
. "$root/scripts/lib/releases.sh"
arch="$(mac_arch)" || exit 1
app="${1:-$root/dist/$version$(mac_arch_suffix "$arch")/export/Ardia.app}"

feed="$(/usr/libexec/PlistBuddy -c 'Print :SUFeedURL' "$app/Contents/Info.plist")"
case "$feed" in
  https://*) ;;
  *) echo "FAIL  feed URL is https  ($feed)"; exit 1 ;;
esac
if ! xml="$(curl -fsSL --max-time 20 --retry 2 "$feed" 2>&1)"; then
  if [ $before = 1 ] && [ "$arch" != arm64 ]; then
    upstream="$LATEST_DOWNLOAD_URL/$(mac_feed_name "$arch")"
    redirect="$(curl -sS -o /dev/null --max-time 20 -w '%{http_code} %{redirect_url}' "$feed" 2>/dev/null || true)"
    case "${redirect% }" in
      "301 $upstream" | "302 $upstream" | "307 $upstream" | "308 $upstream") ;;
      *) echo "FAIL  feed redirects to $upstream  ($feed answers '${redirect% }')"; exit 1 ;;
    esac
    status="$(curl -sS -o /dev/null -L --max-time 20 -w '%{http_code}' "$upstream" 2>/dev/null || true)"
    if [ "$status" = 404 ]; then
      feed_name="$(mac_feed_name "$arch")"
      if ! carried="$(gh api --paginate "repos/$REPO/releases?per_page=100" --jq ".[] | select(any(.assets[]; .name == \"$feed_name\")) | .tag_name" 2>/dev/null)"; then
        echo "FAIL  feed answers  ($upstream is a 404, and the release history couldn't be read to show no release ever published $feed_name)"
        exit 1
      fi
      if [ -n "$carried" ]; then
        echo "FAIL  feed answers  ($upstream is a 404, but $(awk 'NR == 1' <<<"$carried") already published $feed_name: the $arch feed is lost from the latest release, put it back before publishing)"
        exit 1
      fi
      echo "PASS  feed redirects to $upstream, and no release has published $feed_name yet: the first $arch publish starts it  ($feed)"
      exit 0
    fi
    echo "FAIL  feed answers  ($upstream answers ${status:-nothing}, not an appcast or the first release's 404)"
    exit 1
  fi
  echo "FAIL  feed answers  ($feed: $xml)"
  exit 1
fi
listed="$(grep -o 'shortVersionString>[^<]*' <<< "$xml" | awk 'NR == 1' | sed 's/.*>//' || true)"
if ! grep -q 'xmlns:sparkle' <<< "$xml"; then
  echo "FAIL  feed is a Sparkle appcast  ($feed)"
  exit 1
fi
if [ $before = 1 ]; then
  echo "PASS  feed answers with an appcast  ($feed, latest ${listed:-none})"
elif [ "$listed" = "$version" ]; then
  echo "PASS  feed lists $version  ($feed)"
else
  echo "FAIL  feed lists $version  ($feed lists ${listed:-nothing})"
  exit 1
fi
