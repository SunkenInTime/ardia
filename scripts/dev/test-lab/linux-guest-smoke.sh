#!/usr/bin/env bash
set -uo pipefail

usage="usage: linux-guest-smoke.sh --package FILE --smoke DIR --out DIR [--expected-version V] [--modes x11,wayland] [--timeout-seconds N] [--require-ubo]
  Runs inside the Linux test VM. --smoke is a copy of the repo's scripts/build/linux. For x11 it starts its own Xvfb, runs
  smoke.mjs on it with --no-xvfb while scrot grabs the screen, and keeps the grab with the most of the smoke page's
  magenta as x11-page.png; for wayland it runs smoke.mjs --wayland on a headless sway (grim writes wayland-*.png).
  Writes <out>/<mode>/results.json per mode and <out>/summary.json, and exits non-zero when any mode failed."

package="" smoke="" out="" expected="" modes="x11,wayland" timeout=180 require_ubo=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --package) package="${2:?}"; shift 2 ;;
    --smoke) smoke="${2:?}"; shift 2 ;;
    --out) out="${2:?}"; shift 2 ;;
    --expected-version) expected="${2:?}"; shift 2 ;;
    --modes) modes="${2:?}"; shift 2 ;;
    --timeout-seconds) timeout="${2:?}"; shift 2 ;;
    --require-ubo) require_ubo=1; shift ;;
    -h | --help) echo "$usage"; exit 0 ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
done
[ -f "$package" ] && [ -f "$smoke/smoke.mjs" ] && [ -n "$out" ] || { echo "$usage" >&2; exit 2; }
mkdir -p "$out"

common=(--package "$package" --timeout-seconds "$timeout")
[ -z "$expected" ] || common+=(--expected-version "$expected")
[ "$require_ubo" = 0 ] || common+=(--require-ubo)

magenta_pixels() {
  convert "$1" -fill black +opaque "#FF00FF" -fill white -opaque "#FF00FF" -format "%[fx:round(mean*w*h)]" info: 2>/dev/null || echo 0
}

run_x11() {
  local dir="$out/x11" display="" xvfb snap status best=0 frame count shots
  mkdir -p "$dir/frames"
  Xvfb -displayfd 9 -screen 0 1280x1024x24 -nolisten tcp 9>"$dir/display" >"$dir/xvfb.log" 2>&1 &
  xvfb=$!
  for _ in $(seq 1 100); do
    [ -s "$dir/display" ] && display=":$(awk 'NR == 1 {print $1}' "$dir/display")" && DISPLAY="$display" xdpyinfo >/dev/null 2>&1 && break
    display=""
    sleep 0.1
  done
  [ -n "$display" ] || { echo "Xvfb never reported a display (xvfb.log)" >"$dir/run.log"; kill "$xvfb" 2>/dev/null; return 1; }
  (
    for shot in $(seq -w 1 90); do
      DISPLAY="$display" scrot -o -z "$dir/frames/$shot.png" >/dev/null 2>&1 || true
      sleep 2
    done
  ) &
  snap=$!
  DISPLAY="$display" timeout -k 30s 15m node "$smoke/smoke.mjs" "${common[@]}" --no-xvfb --out "$dir" >"$dir/run.log" 2>&1
  status=$?
  kill "$snap" 2>/dev/null
  wait "$snap" 2>/dev/null
  kill "$xvfb" 2>/dev/null
  wait "$xvfb" 2>/dev/null
  shots=0
  for frame in "$dir"/frames/*.png; do
    [ -f "$frame" ] || continue
    shots=$((shots + 1))
    count="$(magenta_pixels "$frame")"
    if [ "${count%.*}" -gt "$best" ]; then best="${count%.*}"; cp "$frame" "$dir/x11-page.png"; fi
  done
  if [ ! -f "$dir/x11-page.png" ]; then
    for frame in "$dir"/frames/*.png; do [ -f "$frame" ] && cp "$frame" "$dir/x11-page.png"; done
  fi
  printf '{"frames":%s,"best_magenta_pixels":%s}\n' "$shots" "$best" >"$dir/screens.json"
  rm -rf "$dir/frames"
  return "$status"
}

run_wayland() {
  local dir="$out/wayland"
  mkdir -p "$dir"
  env -u DISPLAY -u WAYLAND_DISPLAY timeout -k 30s 15m node "$smoke/smoke.mjs" "${common[@]}" --wayland --out "$dir" >"$dir/run.log" 2>&1
}

overall=0
summary="{"
IFS=, read -ra wanted <<<"$modes"
for mode in "${wanted[@]}"; do
  case "$mode" in
    x11) run_x11; status=$? ;;
    wayland) run_wayland; status=$? ;;
    *) echo "unknown mode $mode" >&2; exit 2 ;;
  esac
  ok=false
  if [ -f "$out/$mode/results.json" ] && [ "$(node -p "require('$out/$mode/results.json').ok" 2>/dev/null)" = true ] && [ "$status" = 0 ]; then ok=true; else overall=1; fi
  [ ! -d "$out/$mode/scratch-data/logs" ] || cp -R "$out/$mode/scratch-data/logs" "$out/$mode/app-logs"
  rm -rf "$out/$mode/scratch-data"
  summary="$summary\"$mode\":{\"ok\":$ok,\"exit\":$status},"
  echo "$mode: ok=$ok exit=$status"
done
printf '%s"ok":%s}\n' "$summary" "$([ "$overall" = 0 ] && echo true || echo false)" >"$out/summary.json"
cat "$out/summary.json"
exit "$overall"
