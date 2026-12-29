#!/usr/bin/env bash
set -euo pipefail

usage="usage: delta-test.sh <installed app, as published> <dist> <version>
  Runs the release's own appcast item, deltas included, against an untouched copy of a published build: the real
  bundle id, signature and EdDSA key, so Sparkle picks the delta the release built from that build and installs it.
  Only on a disposable CI runner (SMOKE_REAL_IDENTITY=1): Sparkle keeps its state under the real bundle id."
old="${1:?$usage}"
dist="${2:?$usage}"
version="${3:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/lib/harness.sh"
. "$harness_root/scripts/lib/releases.sh"
if [ "${SMOKE_REAL_IDENTITY:-0}" != 1 ] || [ -z "${GITHUB_ACTIONS:-}" ]; then
  echo "SKIP  the delta update on the real identity (CI only: it writes Sparkle state under com.ardia.browser)"
  exit 0
fi
made="$(mktemp -d "${TMPDIR:-/tmp}/ac-delta-test.XXXXXX")" || exit 1
work="$(cd "${made:?}" && pwd -P)" || exit 1
server=""
cleanup() {
  [ -n "$server" ] && { kill "$server"; wait "$server"; } 2>/dev/null || true
  ardia_ls_forget "$work"
  if [[ "${work##*/}" == ac-delta-test.* ]]; then rm -rf "${work:?}"; else echo "error: not deleting $work: it isn't this script's own folder" >&2; fi
}
trap cleanup EXIT
fail() { echo "FAIL  Sparkle installs $version over $from from its delta  ($*)"; exit 1; }
from_build="$(/usr/libexec/PlistBuddy -c "Print :CFBundleVersion" "$old/Contents/Info.plist")"
from="$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$old/Contents/Info.plist") (build $from_build)"
delta_line="$(python3 -I "$here/appcast.py" deltas "$dist/appcast.xml" "$version" | awk -v b="$from_build" '$1 == b')"
if [ -z "$delta_line" ]; then
  echo "INFO  $version has no delta from build $from_build, so the delta path isn't tested"
  exit 0
fi
mkdir -p "$work/feed" "$work/installed" "$work/home"
ditto "$old" "$work/installed/$(basename "$old")"
installed="$work/installed/$(basename "$old")"
for file in "$dist/Ardia-$version.zip" "$dist"/*.delta; do [ -f "$file" ] && cp "$file" "$work/feed/"; done
serve_dir "$work/feed"
python3 -I - "$dist/appcast.xml" "$version" "$REPO_URL/releases/download/v$version/" "http://127.0.0.1:$served_port/" > "$work/feed/appcast.xml" <<'PY'
import re, sys
xml, version, prefix, local = open(sys.argv[1]).read(), *sys.argv[2:]
items = [i for i in re.findall(r"[ \t]*<item>.*?</item>\n?", xml, re.S) if f"<sparkle:shortVersionString>{version}</sparkle:shortVersionString>" in i]
if len(items) != 1:
    sys.exit(f"error: the appcast has {len(items)} items for {version}")
head = xml[: xml.index("<item>")].rstrip(" \t")
tail = xml[xml.rindex("</item>") + len("</item>"):]
print(head + items[0].replace(prefix, local) + tail)
PY
identity="$(signing_identity)"
build_sparkle_tool "$work" "$old" sparkle-host "$identity"
channel="$(python3 -I "$here/appcast.py" channel "$dist/appcast.xml" "$version")"
[ "$channel" = stable ] && channel=""
HOME="$work/home" CFFIXED_USER_HOME="$work/home" SPARKLE_HOST_WANT_DELTA=1 timeout 300 "$work/sparkle-host" "$installed" \
  "http://127.0.0.1:$served_port/appcast.xml" "$version" $channel > "$work/sparkle.log" 2>&1 \
  || { sed 's/^/      /' "$work/sparkle.log"; fail "Sparkle didn't install it"; }
sed 's/^/      /' "$work/sparkle.log"
codesign --verify --deep --strict "$installed" 2>/dev/null || fail "the installed bundle isn't sealed"
mkdir -p "$work/new" && ditto -x -k "$dist/Ardia-$version.zip" "$work/new"
new="$(ls -d "$work/new"/*.app | awk 'NR == 1')"
cdhash() { codesign -dvvv "$1" 2>&1 | sed -n 's/^CDHash=//p'; }
[ -n "$(cdhash "$new")" ] && [ "$(cdhash "$installed")" = "$(cdhash "$new")" ] || fail "the installed bundle isn't the release's"
echo "PASS  Sparkle on $from installs $version from its delta, on the real identity (${channel:-stable} channel)"
