#!/usr/bin/env bash
set -Eeuo pipefail

usage="usage: signed-carryover.sh <React Native app or previous GPUI build> <GPUI app>
  The carry-over on the real keychain: both apps signed with one Apple Development identity of the team under one
  test bundle id, started as installed copies (no ARDIA_DATA_DIR, so no mock keychain and no DevTools) in the user's
  own home, their data under the test bundle id's folders, with a throwaway keychain as the only and default one.
  The server gives out the cookie, a new random one each time, only until the old app has ended: a tab the new app
  restores can't fetch it again.
  A fake home would hide it: the Security framework reads the keychain list from the home. The old app
  creates the Ardia Safe Storage item and stores a cookie encrypted with it; the GPUI app must decrypt that cookie,
  which the local server sees in its next request. Both get an empty local feed, so neither updates itself, and the
  new app must have asked it before it quits.
  CI only (SMOKE_REAL_IDENTITY=1 on a runner GitHub hosts, with no real Ardia on it): it changes the user's keychains
  and writes in their home for the run. Anywhere else on GitHub Actions a refusal fails; on a person's Mac it skips.
  A GitHub runner is one whose user is runner and that has at least one of the files in github_signs below. There is no
  exception: its tests bring a runner user, such a file and stand-ins for every tool that changes something. They run on
  a GitHub runner or on the test Mac named by its real host name (hostname -s):
  SIGNED_CARRY_TEST_HOST=instabox-lubeman-1 node --test scripts/release/signed-carryover.test.mjs"
old="${1:?$usage}"
gpui="${2:?$usage}"
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/lib/harness.sh"
. "$harness_root/scripts/release/keychains.sh"
github_signs="/Users/runner/hostedtoolcache /Users/runner/work /Users/runner/imagedata.json /opt/hca/hosted-compute-agent /opt/hostedtoolcache /home/runner/work"
not_a_github_runner() {
  local sign
  [ "$(id -un)" = runner ] || { echo "the user is $(id -un), not runner"; return; }
  for sign in $github_signs; do [ ! -e "$sign" ] || return 0; done
  echo "none of the files of a GitHub runner is here: $github_signs"
}
refusal() {
  local place tool missing
  if [ -z "${GITHUB_ACTIONS:-}" ]; then
    echo "CI only: it sets a throwaway keychain as the default"
  elif missing="$(not_a_github_runner)"; [ -n "$missing" ]; then
    echo "GITHUB_ACTIONS is set, but this isn't a GitHub runner: $missing"
  elif [ "${SMOKE_REAL_IDENTITY:-0}" != 1 ]; then
    echo "SMOKE_REAL_IDENTITY isn't 1"
  elif [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
    echo "this runner isn't hosted by GitHub, and it sets a throwaway keychain as the default"
  else
    for tool in security codesign ditto swiftc sqlite3 open defaults python3 openssl pgrep pkill timeout; do
      if ! command -v "$tool" >/dev/null; then echo "no $tool on the search path"; return; fi
    done
    for place in /Applications/Ardia.app "$HOME/Applications/Ardia.app" "$HOME/Library/Application Support/com.ardia.browser"; do
      if [ -e "$place" ]; then echo "this Mac has a real Ardia: $place"; return; fi
    done
    if security find-generic-password -s "Ardia Safe Storage" >/dev/null 2>&1; then
      echo "this Mac has a real Ardia: its Ardia Safe Storage keychain item"
    fi
  fi
}
refused="$(refusal)"
if [ -n "$refused" ]; then
  if [ -n "${GITHUB_ACTIONS:-}" ]; then
    echo "FAIL  the carry-over on the real keychain wasn't tested ($refused)"
    exit 1
  fi
  echo "SKIP  the carry-over on the real keychain ($refused)"
  exit 0
fi
plist() {
  python3 -I - "$1/Contents/Info.plist" "${@:2}" <<'PY'
import plistlib, sys
path, action, *rest = sys.argv[1:]
with open(path, "rb") as file:
    info = plistlib.load(file)
if action == "kind":
    mark, commit = info.get("ArdiaMacApp"), info.get("ArdiaGpuiCommit")
    kind = "gpui" if mark == "gpui" else "react-native" if mark is None and commit is None else sys.exit(f"it isn't clear which app this is: ArdiaMacApp {mark!r}, ArdiaGpuiCommit {commit!r}")
    print(kind, info["CFBundleShortVersionString"])
else:
    info.update(zip(rest[::2], rest[1::2]))
    with open(path, "wb") as file:
        plistlib.dump(info, file)
PY
}
kinds="$(plist "$old" kind && plist "$gpui" kind)" || { echo "FAIL  the carry-over on the real keychain wasn't tested (an app's Info.plist doesn't say which app it is, above)"; exit 1; }
{ read -r between old_version; read -r new_kind new_version; } <<<"$kinds"
[ "$new_kind" = gpui ] || { echo "FAIL  the carry-over on the real keychain wasn't tested (the new app $new_version is the React Native app)"; exit 1; }
if [ "$between" = gpui ]; then
  old_app="the previous GPUI build" new_app="the new GPUI build" old_feed=ARDIA_UPDATE_FEED=
else
  old_app="the React Native app" new_app="the GPUI app" old_feed=ARDIA_INSTANCE=updateFeed=
fi
cookie="$(openssl rand -hex 8)"
echo "INFO  from $old_app $old_version to $new_app $new_version"
test_id="com.ardia.browser.signedcarry"
made="$(mktemp -d "${TMPDIR:-/tmp}/ac-signed-carry.XXXXXX")" || exit 1
work="$(cd "${made:?}" && pwd -P)" || exit 1
[[ "$work" == /*/ac-signed-carry.?????? ]] || { echo "error: the work folder isn't one this script made: $work" >&2; exit 1; }
keychain="$work/carry.keychain-db"
data="$HOME/Library/Application Support/$test_id"
keychain_password="$(openssl rand -hex 16)"
if [ -n "${SIGNED_CARRY_RESTORE:-}" ]; then
  restore_file="$SIGNED_CARRY_RESTORE"
  [ -s "$restore_file" ] || { echo "error: no keychain snapshot at $restore_file: the workflow takes it before it imports the smoke identity" >&2; exit 1; }
else
  restore_file="$work/keychains.restore"
  save_keychains "$restore_file"
fi
server=""
waiting=""
saved_settings="$(cat "$restore_file")"
how_to_set_keychains_back() {
  echo "      set the default back:     security default-keychain -d user -s \"$(head -1 <<<"$saved_settings")\""
  echo "      set the search list back: security list-keychains -d user -s $(tail -n +2 <<<"$saved_settings" | sed 's/.*/"&"/' | tr '\n' ' ')"
}
put_keychains_back() {
  if [ ! -s "$restore_file" ]; then
    restore_file="$work/keychains.restore"
    mkdir -p "$work" && printf '%s\n' "$saved_settings" > "$restore_file" || return 1
  fi
  restore_keychains "$restore_file"
}
cleanup_ends=""
limited() {
  local seconds="$1" left=$((${cleanup_ends:-$((SECONDS + $1))} - SECONDS))
  shift
  [ "$left" -ge 1 ] || left=1
  [ "$seconds" -le "$left" ] || seconds="$left"
  timeout -k 1 "$seconds" "$@"
}
running_from() {
  trap - ERR
  local found code=0
  found="$(limited 5 pgrep -f "$(started_from "$1")")" || code=$?
  [ "$code" -le 1 ] || return 2
  printf '%s' "$found" | tr '\n' ' '
}
stop_apps() {
  local pid left="" unread=0
  for _ in $(seq 1 20); do
    if left="$(running_from "$work/")"; then
      [ -n "$left" ] || return 0
      for pid in $left; do kill -KILL "$pid" 2>/dev/null; done
    else
      unread=$((unread + 1))
      if [ "$unread" = 3 ]; then
        echo "FAIL  the list of running processes couldn't be read, so a test app could still be running and reach the keychains"
        return 1
      fi
    fi
    sleep 0.1
  done
  echo "FAIL  a test app is still running and could reach the keychains: process $left"
  return 1
}
leave_the_rest() {
  if [ "$1" = keychains ]; then
    echo "FAIL  the keychain settings, the test keychain and the test data were left as they are. Once no test app is running:"
    echo "      stop what is left:        pkill -KILL -f \"^$work/\""
    how_to_set_keychains_back
  else
    echo "FAIL  the keychain settings are back, but the test keychain and the test data were left. Once no test app is running:"
    echo "      stop what is left:        pkill -KILL -f \"^$work/\""
  fi
  echo "      delete the test keychain: security delete-keychain \"$keychain\""
  echo "      delete the test data:     rm -rf \"$data\" \"$HOME/Library/Caches/$test_id\" \"$HOME/Library/Saved Application State/$test_id.savedState\" \"$work\"; defaults delete $test_id"
}
stop_server() {
  kill "$server"
  for _ in $(seq 1 50); do kill -0 "$server" || break; sleep 0.1; done
  kill -0 "$server" && kill -KILL "$server"
  wait "$server"
}
cleanup() {
  local code=$?
  cleanup_ends=$((SECONDS + 60))
  trap - EXIT ERR
  trap '' INT TERM HUP
  set +e
  security() { limited "${SIGNED_CARRY_SECURITY_SECONDS:-10}" security "$@"; }
  if [ -n "$waiting" ]; then
    limited 5 pkill -KILL -P "$waiting"
    kill -KILL "$waiting" 2>/dev/null
  fi
  chmod a-x "$work"/old/Ardia.app/Contents/MacOS/* "$work"/gpui/Ardia.app/Contents/MacOS/* 2>/dev/null
  if ! stop_apps; then
    leave_the_rest keychains
    [ -z "$server" ] || stop_server 2>/dev/null
    exit "$((code ? code : 1))"
  fi
  if ! put_keychains_back; then
    echo "FAIL  the keychains weren't put back as they were"
    how_to_set_keychains_back
    [ "$code" != 0 ] || code=1
  fi
  if ! stop_apps; then
    leave_the_rest data
    [ -z "$server" ] || stop_server 2>/dev/null
    exit "$((code ? code : 1))"
  fi
  [ -z "$server" ] || stop_server 2>/dev/null
  security delete-keychain "$keychain" 2>/dev/null
  limited 5 defaults delete "$test_id" >/dev/null 2>&1
  limited 10 rm -rf "$data" "$HOME/Library/Caches/$test_id" "$HOME/Library/Saved Application State/$test_id.savedState"
  limited 10 bash "$harness_root/scripts/lib/launchservices.sh" forget "$work"
  if [[ "${work##*/}" == ac-signed-carry.* ]]; then limited 10 rm -rf "${work:?}"; else echo "error: not deleting $work: it isn't this script's own folder" >&2; fi
  exit "$code"
}
trap cleanup EXIT
trap 'trap "" INT TERM HUP; exit 130' INT
trap 'trap "" INT TERM HUP; exit 143' TERM
trap 'trap "" INT TERM HUP; exit 129' HUP
trap 'echo "FAIL  the carry-over on the real keychain stopped at line $LINENO: $BASH_COMMAND"' ERR
status=0
check() { if [ "$2" = 1 ]; then echo "PASS  $1${3:+  ($3)}"; else echo "FAIL  $1${3:+  ($3)}"; status=1; fi; }

security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
identity="$(signing_identity)"
if [ "$identity" = - ] && [ "$between" = gpui ]; then
  echo "FAIL  the carry-over between two GPUI builds on the real keychain wasn't tested (no Apple identity with a team to sign the copies with: SMOKE_CERTIFICATE_P12)"
  exit 1
fi
if [ "$identity" = - ]; then
  echo "SKIP  the carry-over on the real keychain: it needs copies signed by an Apple identity with a team (SMOKE_CERTIFICATE_P12), and this run signs ad hoc, which uses the mock keychain"
  exit 0
fi

plain_entitlements="$work/plain.entitlements"
cat > "$plain_entitlements" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>com.apple.security.automation.apple-events</key>
	<true/>
	<key>com.apple.security.device.camera</key>
	<true/>
	<key>com.apple.security.device.audio-input</key>
	<true/>
</dict>
</plist>
PLIST
copy_as_test() {
  local from="$1" to="$2"
  ditto "$from" "$to"
  rm -f "$to/Contents/embedded.provisionprofile"
  plist "$to" set CFBundleIdentifier "$test_id" CFBundleName "Ardia Signed Carry"
  codesign --force --timestamp=none --options runtime --entitlements "$plain_entitlements" --sign "$identity" "$to"
  codesign --verify --deep --strict "$to"
}
copy_as_test "$old" "$work/old/Ardia.app"
copy_as_test "$gpui" "$work/gpui/Ardia.app"
swiftc -O "$here/quit.swift" -o "$work/quit" 2>"$work/swiftc.log" || { sed 's/^/      /' "$work/swiftc.log"; exit 1; }
codesign --force --timestamp=none --sign "$identity" "$work/quit"
isolate_keychain "$keychain"

rm -rf "$data"
mkdir -p "$data" "$work/www"
printf '{"version":1,"completedAt":1,"introMusicMuted":true}' > "$data/onboarding.json"
python3 -I -u - "$work/www/requests.log" "$cookie" "$work/old-app-ended" > "$work/server.port" 2>"$work/server.err" <<'PY' &
import http.server, os, socketserver, sys
class LocalServer(http.server.ThreadingHTTPServer):
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]
log = open(sys.argv[1], "a", buffering=1)
class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        page = self.path.split("?")[0]
        if page.endswith("/appcast.xml"):
            log.write(f"{page} asked\n")
            self.send_response(200)
            self.send_header("Content-Type", "application/rss+xml")
            self.end_headers()
            self.wfile.write(b'<?xml version="1.0"?><rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle" version="2.0"><channel><title>Ardia</title></channel></rss>')
            return
        sets, ended = self.path.startswith("/set"), os.path.exists(sys.argv[3])
        log.write(f"{self.path} cookie={self.headers.get('Cookie', '')}{' (no cookie given: the old app has ended)' if sets and ended else ''}\n")
        self.send_response(200)
        if sets and not ended:
            self.send_header("Set-Cookie", f"signed_carry={sys.argv[2]}; Max-Age=31536000; Path=/")
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        seen = f'<img src="/seen{self.path}">'.encode() if not self.path.startswith("/seen") else b""
        self.wfile.write(b"<!doctype html><title>signed carry</title>ok" + seen)
    def log_message(self, *args):
        pass
server = LocalServer(("127.0.0.1", 0), Page)
print(server.server_port, flush=True)
server.serve_forever()
PY
server=$!
for _ in $(seq 1 50); do [ -s "$work/server.port" ] && break; sleep 0.1; done
port="$(head -1 "$work/server.port")"
[ -n "$port" ] || { [ -s "$work/server.err" ] && cat "$work/server.err" >&2; echo "error: the local server didn't start" >&2; exit 1; }
feeds="http://127.0.0.1:$port"

answer=""
ask() {
  open_until_seen "$@" > "$work/answer" &
  waiting=$!
  wait "$waiting" || true
  waiting=""
  answer="$(cat "$work/answer")"
}
started=$(date +%s)
OPEN_UNTIL_ALSO_ASKED=/old/appcast.xml ask "$work/old/Ardia.app" "" "http://127.0.0.1:$port/set" /set "$work/www/requests.log" "$work/old.log" "$work/quit" "$old_feed$feeds/old/appcast.xml"
first="$answer"
check "$old_app, signed, loaded the page that sets the cookie" "$([ -n "$first" ] && echo 1 || echo 0)" "$first"
[ -n "$first" ] || explain_launch "$work/old.log" "$started" Ardia
grep -q "^/old/appcast.xml " "$work/www/requests.log" && ok=1 || ok=0
check "$old_app asked the local feed for updates, not the real one" $ok
security find-generic-password -s "Ardia Safe Storage" -a "Ardia" "$keychain" >/dev/null 2>&1 && ok=1 || ok=0
[ "$ok" = 1 ] && same_item=" with the same keychain item" || same_item=""
check "it created the Ardia Safe Storage item in the default keychain" $ok
cookies="$(sqlite3 -readonly "file:$data/Chromium/Default/Cookies?immutable=1" "select hex(substr(encrypted_value,1,3)) from cookies where name = 'signed_carry'" 2>/dev/null || true)"
check "the cookie is stored encrypted with the Safe Storage key (v10)" "$([ "$cookies" = 763130 ] && echo 1 || echo 0)" "${cookies:-no row}"
left="" unread=0
for _ in $(seq 1 50); do
  if left="$(running_from "$work/old/Ardia.app/Contents/MacOS/")"; then
    [ -n "$left" ] || break
  else
    unread=$((unread + 1))
    [ "$unread" -lt 3 ] || { echo "FAIL  the list of running processes couldn't be read, so $old_app could still be running and answer for the new app"; exit 1; }
  fi
  sleep 0.1
done
[ -z "$left" ] || { echo "FAIL  $old_app is still running, so it could answer for the new app: process $left"; exit 1; }
: > "$work/old-app-ended"
old_lines="$(awk 'END { print NR }' "$work/www/requests.log")"
asked_by_new() { tail -n "+$((old_lines + 1))" "$work/www/requests.log" | grep "^$1 " || true; }
started=$(date +%s)
OPEN_UNTIL_ALSO_ASKED=/gpui/appcast.xml ask "$work/gpui/Ardia.app" "" "http://127.0.0.1:$port/check" /check "$work/www/requests.log" "$work/gpui.log" "$work/quit" ARDIA_UPDATE_FEED="$feeds/gpui/appcast.xml"
ok=0 second=""
while IFS= read -r request; do
  second="$request"
  [[ "; ${second#*cookie=};" == *"; signed_carry=$cookie;"* ]] && ok=1 || { ok=0; break; }
done < <(asked_by_new /check)
check "$new_app, signed like it, decrypted the cookie$same_item and sent it" $ok "${second:-no request}"
[ "$ok" = 1 ] || explain_launch "$work/gpui.log" "$started" Ardia
again="$(asked_by_new /set | tail -1)"
if [ -n "$again" ]; then echo "INFO  $new_app asked for /set again and got no cookie there: $again"; else echo "INFO  $new_app didn't ask for /set again"; fi
if [ "$between" = react-native ]; then
  [ -f "$data/gpui-adopted.json" ] && ok=1 || ok=0
  check "the GPUI app kept its backup of the React Native documents first" $ok
fi
[ -n "$(asked_by_new /gpui/appcast.xml)" ] && ok=1 || ok=0
check "$new_app asked the local feed for updates, not the real one" $ok
if [ "$between" = gpui ] && [ "$status" = 0 ]; then
  echo "INFO  this proves that the new GPUI build still gets its key from the keychain item the previous one made, under a test bundle id and a test signature; it doesn't prove it for the item of someone who already uses Ardia"
fi
exit $status
