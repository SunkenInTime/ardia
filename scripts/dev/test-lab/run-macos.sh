#!/usr/bin/env bash
set -euo pipefail
. "$(dirname "$0")/lib.sh"

usage="usage: run-macos.sh [--host HOST] (--release TAG | --dmg FILE | --app DIR) [--arch arm64|x86_64] [--out DIR]
                    [--expected-version V] [--no-launch-check] [--keep]
  Tests a macOS Ardia build as a hidden instance on a lab Mac (or this Mac): copies the app out of the .dmg into a
  scratch run dir, runs scripts/dev/test-lab/macos-check.mjs (open -g -n --arch, ARDIA_BACKGROUND=1, ARDIA_TEST_INPUT=1, a
  short scratch ARDIA_DATA_DIR under ~, control-socket hello/status/new_tab/input/quit, focus and architecture checks)
  and scripts/release/launch-check.sh (uBlock Origin ready, signature intact), then pulls back results.
  --host HOST        ssh alias of the lab Mac (default ARDIA_LAB_HOST, or this Mac when unset or 'local')
  --release TAG      download Ardia-<version>[-x86_64].dmg from that GitHub release (sha256-checked)
  --arch ARCH        arm64 (default) or x86_64, which runs under Rosetta 2 and needs an x86_64 slice
  --keep             keep the scratch app copy and data dir
  ARDIA_LAB_DATA_NAME names the scratch data dir under ~/.ardia-lab (default random); it must not exist yet, and the
  run deletes only directories it created itself
  Never launches or touches an app under /Applications. Prints the summary JSON last."

host="" tag="" dmg="" app="" arch="arm64" out="" expected="" launch_check=1 keep=0 run_id=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --host) host="${2:?--host needs a value}"; shift 2 ;;
    --release) tag="${2:?--release needs a value}"; shift 2 ;;
    --dmg) dmg="${2:?--dmg needs a value}"; shift 2 ;;
    --app) app="${2:?--app needs a value}"; shift 2 ;;
    --arch) arch="${2:?--arch needs a value}"; shift 2 ;;
    --out) out="${2:?--out needs a value}"; shift 2 ;;
    --expected-version) expected="${2:?--expected-version needs a value}"; shift 2 ;;
    --no-launch-check) launch_check=0; shift ;;
    --keep) keep=1; shift ;;
    --run-id) run_id="${2:?}"; shift 2 ;;
    -h | --help) echo "$usage"; exit 0 ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
done
sources=0
for given in "$tag" "$dmg" "$app"; do [ -z "$given" ] || sources=$((sources + 1)); done
[ "$sources" = 1 ] || { echo "$usage" >&2; exit 2; }
case "$arch" in arm64 | x86_64) ;; *) die "--arch is arm64 or x86_64, got '$arch'" ;; esac
[ -z "$tag" ] || { version="$(release_version "$tag")"; expected="${expected:-$version}"; }
if [ -n "$dmg" ]; then
  [ -f "$dmg" ] || die "no dmg at $dmg"
  case "$dmg" in *.dmg) ;; *) die "--dmg takes a .dmg, got $dmg" ;; esac
fi
if [ -n "$app" ]; then
  app="${app%/}"
  [ -d "$app/Contents" ] || die "no app bundle at $app"
  ! installed_app "$app" || die "never an installed app: $app resolves to $(real_path "$app")"
  app="$(real_path "$app")"
fi
[ -z "$expected" ] || [[ "$expected" =~ ^[0-9A-Za-z.~+-]+$ ]] || die "--expected-version looks like 0.2.51-nightly.3, got '$expected'"
host="$(lab_host "$host")"
if [ -n "$run_id" ]; then run_id="$(safe_id "$run_id" "--run-id")"; else run_id="$(lab_run_id "macos-$arch")"; fi
out="${out:-$lab_root/results/$run_id}"

forward=(--arch "$arch" --run-id "$run_id")
[ -z "$expected" ] || forward+=(--expected-version "$expected")
[ "$launch_check" = 1 ] || forward+=(--no-launch-check)
[ "$keep" = 0 ] || forward+=(--keep)

if [ "$host" != local ]; then
  remote="$lab_remote_root/runs/$run_id"
  note "syncing scripts to $host:$remote"
  remote_sh "$host" 'cd ~ && mkdir -p "$1/repo" "$1/out"' "$remote"
  tar -C "$repo_root" -cf - scripts version.env engine/engine-key.sh | remote_sh "$host" 'cd ~ && tar -C "$1/repo" -xf -' "$remote"
  staged=""
  if [ -n "$tag" ]; then
    forward+=(--release "$tag")
  elif [ -n "$dmg" ]; then
    note "copying $(basename "$dmg") to $host"
    staged="$remote/input.dmg"
    remote_sh "$host" 'cd ~ && cat >"$1"' "$staged" <"$dmg"
    forward+=(--dmg "$staged")
  else
    note "copying $(basename "$app") to $host"
    staged="$remote/input/Ardia.app"
    tar -C "$(dirname "$app")" -cf - "$(basename "$app")" | remote_sh "$host" 'cd ~ && mkdir -p "$1/input" && tar -C "$1/input" -xf - && { [ "$2" = Ardia.app ] || mv "$1/input/$2" "$1/input/Ardia.app"; }' "$remote" "$(basename "$app")"
    forward+=(--app "$staged")
  fi
  status=0
  remote_sh "$host" 'cd ~ && script="$1/repo/scripts/dev/test-lab/run-macos.sh" && shift && "$script" "$@"' "$remote" --out "$remote/out" "${forward[@]}" || status=$?
  mkdir -p "$out"
  remote_sh "$host" 'cd ~ && tar -C "$1/out" -cf - .' "$remote" | tar -C "$out" -xf -
  [ "$keep" = 1 ] || remote_sh "$host" 'cd ~ && rm -rf "$1/repo" "$1/input" "$1/input.dmg"' "$remote"
  note "results: $out"
  exit "$status"
fi

[ "$(uname -s)" = Darwin ] || die "run-macos.sh runs on a Mac"
run_dir="$lab_root/runs/$run_id"
data_parent="$HOME/.ardia-lab"
data_name="$(safe_id "${ARDIA_LAB_DATA_NAME:-$(python3 -I -c 'import secrets; print(secrets.token_hex(6))')}" "ARDIA_LAB_DATA_NAME")"
data_dir="$data_parent/$data_name"
claim_token="$(python3 -I -c 'import secrets; print(secrets.token_hex(16))')"
mkdir -p "$run_dir" "$out"
[ ! -L "$data_parent" ] || die "$data_parent is a symlink; the scratch data parent must be a real private directory"
[ -d "$data_parent" ] || mkdir -m 700 "$data_parent"
work_dir="$(mktemp -d "$run_dir/macos.XXXXXX")"
mount_point=""
claimed_by_this_run() { [ -d "$1" ] && [ ! -L "$1" ] && [ "$(cat "$1/.ardia-lab-claim" 2>/dev/null || true)" = "$claim_token" ]; }
cleanup() {
  ardia_ls_forget "$work_dir" "${app:-}"
  [ -z "$mount_point" ] || hdiutil detach -quiet -force "$mount_point" >/dev/null 2>&1 || true
  [ "$keep" = 1 ] && return 0
  rm -rf "$work_dir"
  if claimed_by_this_run "$data_dir"; then rm -rf "$data_dir"; fi
}
trap cleanup EXIT

if [ -n "$tag" ]; then
  suffix=""
  [ "$arch" = arm64 ] || suffix="-$arch"
  dmg="$(fetch_release_asset "$tag" "Ardia-$version$suffix.dmg" "$lab_root/cache/releases/$tag")" || {
    [ "$arch" = arm64 ] || die "release $tag has no Ardia-$version$suffix.dmg (an x86_64 build); pass --dmg or --app with an x86_64 or universal build"
    exit 1
  }
fi
if [ -n "$dmg" ]; then
  mount_point="$work_dir/mnt"
  mkdir -p "$mount_point"
  hdiutil attach -quiet -nobrowse -readonly -noautoopen -mountpoint "$mount_point" "$dmg" || die "couldn't attach $dmg"
  bundle="$(find "$mount_point" -maxdepth 1 -name '*.app' -type d | awk 'NR == 1')"
  [ -n "$bundle" ] || die "$dmg holds no .app"
  ditto "$bundle" "$work_dir/Ardia.app"
  hdiutil detach -quiet "$mount_point" && mount_point=""
  app="$work_dir/Ardia.app"
fi

note "hidden-instance check ($arch) of $app"
check_args=(--app "$app" --data "$data_dir" --claim-token "$claim_token" --out "$out/macos-check" --arch "$arch")
[ -z "$expected" ] || check_args+=(--expected-version "$expected")
check_status=0
node "$test_lab_dir/macos-check.mjs" "${check_args[@]}" >&2 || check_status=$?

launch_status=skipped
if [ "$launch_check" = 1 ]; then
  note "release launch check ($arch)"
  if ARDIA_ARCH="$arch" "$repo_root/scripts/release/launch-check.sh" "$app" >"$out/launch-check.log" 2>&1; then
    launch_status=0
  else
    launch_status=$?
  fi
  tail -3 "$out/launch-check.log" >&2
fi

rosetta=false
arch -x86_64 /usr/bin/true >/dev/null 2>&1 && rosetta=true
python3 -I - "$out" "$check_status" "$launch_status" "$rosetta" "$arch" "$(hostname -s)" "$(uname -m)" "$(sw_vers -productVersion)" <<'PY' >"$out/summary.json"
import json, sys
out, check_exit, launch, rosetta, arch, host, host_arch, macos = sys.argv[1:9]
try:
    check = json.load(open(f"{out}/macos-check/results.json"))
except Exception:
    check = {"status": "fail", "unverified": []}
status = check.get("status", "fail")
if check_exit != "0" or launch not in ("0", "skipped"):
    status = "fail"
print(json.dumps({"ok": status != "fail", "status": status, "unverified": check.get("unverified", []), "host": host, "host_arch": host_arch,
                  "macos": macos, "rosetta": rosetta == "true", "arch": arch, "macos_check_exit": int(check_exit), "launch_check": launch}))
PY
note "results: $out"
cat "$out/summary.json"
grep -q '"ok": true' "$out/summary.json"
