harness_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
harness_root="$(git -C "$harness_dir" rev-parse --show-toplevel)"
. "$harness_root/scripts/lib/launchservices.sh"

signing_identity() {
  local identity="${SMOKE_SIGNING_IDENTITY:-}"
  [ -n "$identity" ] || identity="$(security find-identity -v -p codesigning | awk '/"Apple Development/ { print $2; exit }')"
  [ -n "$identity" ] || [ "${SMOKE_ADHOC_FALLBACK:-0}" != 1 ] || identity="-"
  [ -n "$identity" ] || { echo "error: no Apple Development identity to sign the test copies with (set SMOKE_SIGNING_IDENTITY, or SMOKE_ADHOC_FALLBACK=1 to sign them ad hoc)" >&2; return 1; }
  printf '%s\n' "$identity"
}

sparkle_sdk() {
  if [ -n "${SPARKLE_SDK:-}" ]; then
    [ -d "$SPARKLE_SDK/Sparkle.framework/Modules" ] || { echo "error: SPARKLE_SDK ($SPARKLE_SDK) holds no Sparkle.framework with Modules" >&2; return 1; }
    printf '%s\n' "$SPARKLE_SDK"
  else
    "$harness_root/scripts/release/sparkle.sh" || { echo "error: no Sparkle SDK to build the test host with (above): set SPARKLE_SDK to a folder holding the Sparkle release's Sparkle.framework" >&2; return 1; }
  fi
}

test_signing_key() {
  local work="$1"
  [ -x "$work/ed25519" ] || swiftc -O "$harness_dir/ed25519.swift" -o "$work/ed25519" 2>/dev/null
  "$work/ed25519" generate "$work/key"
}

build_sparkle_tool() {
  local work="$1" app="$2" name="$3" identity="$4" sdk
  sdk="$(sparkle_sdk)" || return 1
  if [ ! -d "$work/fw/Sparkle.framework" ]; then
    ditto "$app/Contents/Frameworks/Sparkle.framework" "$work/fw/Sparkle.framework"
    codesign --force --deep --timestamp=none --sign "$identity" "$work/fw/Sparkle.framework" 2>/dev/null
  fi
  swiftc -O "$harness_dir/$name.swift" -F "$sdk" -framework Sparkle -Xlinker -rpath -Xlinker "$work/fw" \
    -o "$work/$name" 2>"$work/swiftc.log" || { cat "$work/swiftc.log" >&2; return 1; }
  codesign --force --timestamp=none --sign "$identity" "$work/$name" 2>/dev/null
}

retag() {
  local app="$1" bundle_id="$2" public_key="$3" identity="$4"
  /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier $bundle_id" -c "Set :SUPublicEDKey $public_key" "$app/Contents/Info.plist"
  codesign --force --deep --timestamp=none --sign "$identity" "$app" 2>/dev/null
}

started_from() {
  printf '^%s' "$(printf '%s' "$1" | sed 's/[][\.*^$+?(){}|]/\\&/g')"
}

end_leftovers() {
  local dir="${1:?end_leftovers needs the work folder of the calling script}" code
  for _ in $(seq 1 50); do
    code=0
    pkill -KILL -f "$(started_from "$dir/")" 2>/dev/null || code=$?
    [ "$code" != 1 ] || return 0
    sleep 0.2
  done
  if [ "$code" = 0 ]; then code="is still running"; else code="may still be running (pkill exit $code)"; fi
  echo "FAIL  a build from $dir $code, so the next one must not start on its data"
  return 1
}

free_port() {
  python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}

serve_dir() {
  local dir="$1" port_file err_file
  port_file="$(mktemp "${TMPDIR:-/tmp}/ac-serve.XXXXXX")"
  err_file="$(mktemp "${TMPDIR:-/tmp}/ac-serve-err.XXXXXX")"
  python3 -I -u -c '
import functools, http.server, socketserver, sys
class LocalServer(http.server.ThreadingHTTPServer):
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]
server = LocalServer(("127.0.0.1", 0), functools.partial(http.server.SimpleHTTPRequestHandler, directory=sys.argv[1]))
print(server.server_port, flush=True)
server.serve_forever()
' "$dir" >"$port_file" 2>"$err_file" &
  server=$!
  served_port=""
  for _ in $(seq 1 100); do
    served_port="$(head -1 "$port_file")"
    [ -n "$served_port" ] && break
    kill -0 "$server" 2>/dev/null || break
    sleep 0.1
  done
  if [ -z "$served_port" ] && [ -s "$err_file" ]; then
    cat "$err_file" >&2
  fi
  rm -f "$port_file" "$err_file"
  [ -n "$served_port" ] || { echo "error: couldn't serve $dir" >&2; return 1; }
}

open_until_seen() {
  local app="$1" home="$2" url="$3" seen="$4" requests="$5" output="$6" quit="$7" pid="" deadline pair
  shift 7
  local -a extra=()
  [ -z "$home" ] || extra+=(--env HOME="$home" --env CFFIXED_USER_HOME="$home")
  extra+=(--env ARDIA_BACKGROUND=1)
  for pair in "$@"; do extra+=(--env "$pair"); done
  open -n -g -a "$app" --stdout "$output" --stderr "$output" "${extra[@]}" "$url" || echo "open -a $app failed with exit $?" >> "$output"
  deadline=$((SECONDS + ${OPEN_UNTIL_SEEN_SECONDS:-120}))
  until grep -q "^/seen$seen " "$requests" 2>/dev/null || (( SECONDS >= deadline )); do sleep 1; done
  if [ -n "${OPEN_UNTIL_ALSO_ASKED:-}" ] && grep -q "^/seen$seen " "$requests" 2>/dev/null; then
    deadline=$((SECONDS + ${OPEN_UNTIL_ALSO_ASKED_SECONDS:-60}))
    until grep -q "^$OPEN_UNTIL_ALSO_ASKED " "$requests" 2>/dev/null || (( SECONDS >= deadline )); do sleep 1; done
  fi
  pid="$(pgrep -f "$(started_from "$app/Contents/MacOS/")" 2>/dev/null | head -1 || true)"
  if [ -n "$pid" ]; then
    if ! grep -q "^/seen$seen " "$requests" 2>/dev/null; then
      echo "the page didn't load; where process $pid's main thread was:" >> "$output"
      sample "$pid" 2 -file "$output.sample" >/dev/null 2>&1 || true
      awk '/^Call graph:/ { on = 1; next } on && /^ *[0-9]+ Thread_/ { threads++ } on && threads == 2 { exit } on' "$output.sample" 2>/dev/null \
        | sed -n 1,60p >> "$output" || true
    fi
    "$quit" "$pid" >/dev/null 2>&1 || true
    for _ in $(seq 1 60); do kill -0 "$pid" 2>/dev/null || break; sleep 0.5; done
    if kill -0 "$pid" 2>/dev/null; then kill -KILL "$pid" 2>/dev/null || true; fi
  else
    echo "no process of $app was running when the wait ended" >> "$output"
  fi
  grep "^$seen " "$requests" 2>/dev/null | tail -1 || true
}

explain_launch() {
  local output="$1" since="$2" executable="$3" report
  if [ -s "$output" ]; then tail -25 "$output" | sed 's/^/      app: /'; else echo "      app: (no output)"; fi
  for report in "$HOME"/Library/Logs/DiagnosticReports/"$executable"*; do
    [ -f "$report" ] || continue
    [ "$(stat -f %m "$report")" -ge "$since" ] || continue
    echo "      crash report $(basename "$report"):"
    head -c 2000 "$report" | sed 's/^/        /'
    echo
  done
  if [ "${EXPLAIN_LAUNCH_SYSTEM_LOG:-1}" = 1 ]; then
    timeout 60 log show --style compact --start "$(date -r "$since" '+%Y-%m-%d %H:%M:%S')" \
      --predicate '((process == "amfid" OR process == "taskgated" OR process == "syspolicyd" OR process == "kernel") AND (eventMessage CONTAINS[c] "ardia" OR eventMessage CONTAINS[c] "signature" OR eventMessage CONTAINS[c] "entitlement")) OR process == "SecurityAgent" OR (process == "securityd" AND eventMessage CONTAINS[c] "ardia")' \
      2>/dev/null | tail -20 | sed 's/^/      log: /' || true
  fi
}
