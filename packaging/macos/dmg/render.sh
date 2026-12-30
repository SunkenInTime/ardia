#!/bin/bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
chrome="${CHROME:-}"
if [ -z "$chrome" ]; then
  while IFS= read -r c; do
    [ -x "$c" ] && { chrome="$c"; break; }
  done < <(ls -d "$HOME"/.cache/puppeteer/chrome-headless-shell/mac_arm-*/chrome-headless-shell-mac-arm64/chrome-headless-shell 2>/dev/null | sort -V -r || true
    ls -d "$HOME"/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-mac-*/chrome-headless-shell 2>/dev/null | sort -V -r || true
    echo "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    ls -d "$HOME"/.agent-browser/browsers/chrome-*/"Google Chrome for Testing.app" 2>/dev/null \
      | sort -V -r | sed 's|$|/Contents/MacOS/Google Chrome for Testing|')
fi
[ -n "$chrome" ] && [ -x "$chrome" ] || { echo "error: no Chrome found (set CHROME)" >&2; exit 1; }
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
flags=(--user-data-dir="$tmp/profile" --no-first-run --disable-gpu --hide-scrollbars --allow-file-access-from-files
  --use-mock-keychain --disable-background-networking --disable-component-update --disable-sync
  --window-size=660,384 --virtual-time-budget=8000)
[[ "$chrome" == */chrome-headless-shell ]] || flags+=(--headless=new)
headless() { timeout 60 "$chrome" "${flags[@]}" "$@" "file://$here/background.html" </dev/null 2>/dev/null; }

headless --dump-dom > "$tmp/dom.html" || { echo "error: Chrome failed or timed out ($chrome)" >&2; exit 1; }
grep -q 'data-loaded="true"' "$tmp/dom.html" || { echo "error: ink-dawn.webp didn't load" >&2; exit 1; }

for scale in 1 2; do
  png="$tmp/background.png"
  if [ "$scale" = 2 ]; then png="$tmp/background@2x.png"; fi
  headless --force-device-scale-factor="$scale" --screenshot="$png" >/dev/null \
    || { echo "error: Chrome failed or timed out ($chrome)" >&2; exit 1; }
  size="$(sips -g pixelWidth -g pixelHeight "$png" | awk '/pixelWidth:/ { w=$2 } /pixelHeight:/ { print w "x" $2 }')"
  [ "$size" = "$((660 * scale))x$((384 * scale))" ] \
    || { echo "error: unexpected ${scale}× render size: $size" >&2; exit 1; }
done
tiffutil -cathidpicheck "$tmp/background.png" "$tmp/background@2x.png" -out "$here/background.tiff"
echo "$here/background.tiff"
