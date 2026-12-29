#!/usr/bin/env bash
# Usage: scripts/release/cli-sign-macos.sh <cli folder>
#        scripts/release/cli-sign-macos.sh --check <assets dir> <version>
#   The first form Developer ID-signs bin/ardia, bin/ardia-core, bin/ardia-libc.so, libexec/esbuild and any other
#   Mach-O in an unpacked CLI plugin folder with the hardened runtime and a secure timestamp, submits them to Apple's
#   notary service, fails unless Accepted, and verifies every binary against $APPLE_TEAM_ID without running any built
#   program. The second form verifies both packaged macOS tarballs and their build IDs.
set -euo pipefail

case "${1:-}" in '' | -h | --help) sed -n '2,7s/^# \{0,1\}//p' "$0"; [ -n "${1:-}" ] && exit 0 || exit 64 ;; esac

die() { echo "::error::cli-sign-macos: $*" >&2; exit 1; }

APPLE_TEAM_ID=${APPLE_TEAM_ID:-U5L5T3NGVV}
expect_mach_os=(bin/ardia bin/ardia-core bin/ardia-libc.so libexec/esbuild)
developer_id_g2_sha256=f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a

need() {
  local missing=() name
  for name in "$@"; do [ -n "${!name:-}" ] || missing+=("$name"); done
  [ "${#missing[@]}" = 0 ] || die "missing ${missing[*]}: the macOS command can't be signed and checked, so this build stops and nothing is released"
  [[ "$APPLE_TEAM_ID" =~ ^[A-Z0-9]{10}$ ]] || die "APPLE_TEAM_ID isn't a team ID"
  [ "$(uname -s)" = Darwin ] || die "this needs macOS"
}

requirement() {
  echo "anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"$APPLE_TEAM_ID\""
}

is_expected_mach_o() {
  local rel=$1 expected
  for expected in "${expect_mach_os[@]}"; do
    if [ "$rel" = "$expected" ]; then return 0; fi
  done
  return 1
}

check_mach_o_allowlist() {
  local root=$1 label=$2 file rel expected desc list
  for expected in "${expect_mach_os[@]}"; do
    [ -f "$root/$expected" ] || die "$label has no $expected"
    [ ! -L "$root/$expected" ] || die "$expected in $label is a link"
    desc=$(file -E -b "$root/$expected") || die "could not inspect $expected in $label"
    [[ "$desc" == Mach-O* ]] || die "$expected in $label isn't a Mach-O, so it can't carry the team's signature"
  done
  list=$(mktemp "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/macho-list.XXXXXX")
  if ! find "$root" -type f -print0 >"$list"; then
    rm -f "$list"
    die "could not enumerate files in $label"
  fi
  while IFS= read -r -d '' file; do
    rel=${file#"$root"/}
    if ! desc=$(file -E -b "$file"); then
      rm -f "$list"
      die "could not inspect $rel in $label"
    fi
    if [[ "$desc" == Mach-O* ]] && ! is_expected_mach_o "$rel"; then
      rm -f "$list"
      die "unexpected Mach-O $rel in $label"
    fi
  done <"$list"
  rm -f "$list"
}

verify_tree() {
  local root=$1 label=$2 count=0 file details expected
  check_mach_o_allowlist "$root" "$label"
  for expected in "${expect_mach_os[@]}"; do
    file="$root/$expected"
    codesign --verify --strict --test-requirement="=$(requirement)" "$file" >/dev/null 2>&1 \
      || die "$expected in $label isn't Developer ID-signed by $APPLE_TEAM_ID"
    details=$(codesign -dv "$file" 2>&1)
    [[ "$details" == *"flags="*"runtime"* && "$details" == *"TeamIdentifier=$APPLE_TEAM_ID"* && "$details" == *"Timestamp="* ]] \
      || die "$expected in $label isn't signed with the hardened runtime and a timestamp by $APPLE_TEAM_ID"
    count=$((count + 1))
  done
  echo "$label: $count Mach-Os signed by $APPLE_TEAM_ID with the hardened runtime"
}

build_ids() {
  local pattern
  pattern=${1//./\\.}
  { LC_ALL=C grep -a -o -E "$pattern\+[0-9a-f]{12}" "$2" || true; } | LC_ALL=C sort -u
}

check() {
  local assets version entry name top unpacked links work launcher_ids core_ids
  assets=$(cd "${1:?usage: cli-sign-macos.sh --check <assets dir> <version>}" && pwd)
  version=${2:?usage: cli-sign-macos.sh --check <assets dir> <version>}
  need APPLE_TEAM_ID
  work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/sign-check.XXXXXX")
  trap 'rm -rf "'"$work"'"' EXIT
  for entry in "cli-plugin-$version-macos-arm64.tar.gz:cli" "ardia-cli-$version-macos-arm64.tar.gz:ardia-cli-$version"; do
    name=${entry%%:*}
    top=${entry#*:}
    [ -f "$assets/$name" ] || die "no $name in $assets"
    (cd "$assets" && shasum -a 256 -c "$name.sha256" >/dev/null) || die "$name doesn't match its .sha256"
    unpacked="$work/${name%.tar.gz}"
    mkdir -p "$unpacked"
    tar -xzf "$assets/$name" -C "$unpacked"
    links=$(find "$unpacked" -type l | awk 'NR <= 5')
    [ -z "$links" ] || die "$name has links, which Ardia refuses: $links"
    [ -d "$unpacked/$top" ] || die "$name has no $top/ folder"
    verify_tree "$unpacked/$top" "$name"
    [ "$("$unpacked/$top/bin/ardia" --version)" = "ardia $version" ] || die "the ardia in $name doesn't say $version"
    [ "$("$unpacked/$top/bin/ardia-core" --version)" = "ardia $version" ] || die "the ardia-core in $name doesn't say $version"
    launcher_ids=$(build_ids "$version" "$unpacked/$top/bin/ardia")
    core_ids=$(build_ids "$version" "$unpacked/$top/bin/ardia-core")
    [ -n "$launcher_ids" ] && [ "$launcher_ids" = "$core_ids" ] \
      || die "the ardia and ardia-core in $name are from different builds (ardia: ${launcher_ids:-none}, ardia-core: ${core_ids:-none})"
  done
}

restore_keychains() {
  security list-keychains -d user -s ${previous_keychains[@]+"${previous_keychains[@]}"} >/dev/null 2>&1 || true
  security delete-keychain "$sign_keychain" >/dev/null 2>&1 || true
  rm -rf "$sign_work"
}

sign() {
  local folder keychain keychain_password identity signed=0 file submission status id work line import_output previous_keychain_list openssl3
  folder=$(cd "$1" && pwd)
  need MACOS_CERTIFICATE_P12 MACOS_CERTIFICATE_PASSWORD NOTARY_KEY_P8 NOTARY_KEY_ID NOTARY_ISSUER APPLE_TEAM_ID
  [ -f "$folder/plugin.json" ] || die "$folder isn't the cli plugin folder"
  work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/sign-macos.XXXXXX")
  keychain="$work/signing.keychain-db"
  previous_keychain_list=$(security list-keychains -d user) || die "the keychain search list couldn't be read, so it couldn't be restored after signing"
  previous_keychains=()
  while IFS= read -r line; do
    line=${line#"${line%%[![:space:]]*}"}
    line=${line#\"}
    line=${line%\"}
    [ -z "$line" ] || previous_keychains+=("$line")
  done <<<"$previous_keychain_list"
  sign_work=$work
  sign_keychain=$keychain
  trap restore_keychains EXIT
  keychain_password=$(openssl rand -hex 24)
  echo "::add-mask::$keychain_password"
  printf '%s' "$MACOS_CERTIFICATE_P12" | base64 --decode >"$work/identity.p12" || die "MACOS_CERTIFICATE_P12 isn't base64"
  printf '%s' "$NOTARY_KEY_P8" | base64 --decode >"$work/notary.p8" || die "NOTARY_KEY_P8 isn't base64"
  chmod 600 "$work/identity.p12" "$work/notary.p8"
  security create-keychain -p "$keychain_password" "$keychain"
  security set-keychain-settings -lut 3600 "$keychain"
  security unlock-keychain -p "$keychain_password" "$keychain"
  if ! security import "$work/identity.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null 2>"$work/import.err"; then
    openssl3="$(brew --prefix openssl@3 2>/dev/null)/bin/openssl"
    [ -x "$openssl3" ] || die "the certificate couldn't be imported: $(cat "$work/import.err")"
    PW="$MACOS_CERTIFICATE_PASSWORD" "$openssl3" pkcs12 -in "$work/identity.p12" -passin env:PW -nodes \
      | PW="$MACOS_CERTIFICATE_PASSWORD" "$openssl3" pkcs12 -export -legacy -passout env:PW -out "$work/identity.legacy.p12"
    security import "$work/identity.legacy.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null \
      || die "the certificate couldn't be imported (is MACOS_CERTIFICATE_PASSWORD right?)"
  fi
  curl -fsSL --proto '=https' https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer -o "$work/developer-id-g2.cer" \
    || die "Apple's Developer ID G2 intermediate certificate couldn't be downloaded"
  [ "$(shasum -a 256 "$work/developer-id-g2.cer" | cut -d' ' -f1)" = "$developer_id_g2_sha256" ] \
    || die "Apple's Developer ID G2 intermediate certificate doesn't match its pinned SHA-256"
  import_output=$(security import "$work/developer-id-g2.cer" -k "$keychain" 2>&1) \
    || die "Apple's Developer ID G2 intermediate certificate couldn't be imported: $import_output"
  security set-key-partition-list -S apple-tool:,apple: -s -k "$keychain_password" "$keychain" >/dev/null
  security list-keychains -d user -s "$keychain" ${previous_keychains[@]+"${previous_keychains[@]}"}
  identity=$(security find-identity -v -p codesigning "$keychain" | awk -F'"' -v team="($APPLE_TEAM_ID)" '/Developer ID Application:/ && index($2, team) && !found { print $2; found = 1 }')
  [ -n "$identity" ] || die "the certificate holds no Developer ID Application identity for team $APPLE_TEAM_ID"
  check_mach_o_allowlist "$folder" "the unsigned folder"
  echo "Signing as $identity"
  for expected in "${expect_mach_os[@]}"; do
    file="$folder/$expected"
    signing_output=$(codesign --force --options runtime --timestamp --keychain "$keychain" --sign "$identity" "$file" 2>&1) \
      || die "codesign failed on $expected: $signing_output"
    signed=$((signed + 1))
  done
  echo "Signed $signed Mach-Os"
  verify_tree "$folder" "the signed folder"
  ditto -c -k --keepParent "$folder" "$work/notarize.zip"
  submission=$(xcrun notarytool submit "$work/notarize.zip" --key "$work/notary.p8" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" \
    --wait --timeout 45m --output-format json) || die "notarytool submit failed: $submission"
  status=$(printf '%s' "$submission" | /usr/bin/python3 -I -c 'import json, sys; print(json.load(sys.stdin).get("status", ""))')
  id=$(printf '%s' "$submission" | /usr/bin/python3 -I -c 'import json, sys; print(json.load(sys.stdin).get("id", ""))')
  if [ "$status" != Accepted ]; then
    [ -z "$id" ] || xcrun notarytool log "$id" --key "$work/notary.p8" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER" >&2 || true
    die "notarization came back '$status', not Accepted (submission ${id:-none})"
  fi
  echo "Notarized: submission $id Accepted"
}

if [ "$1" = --check ]; then
  shift
  check "$@"
else
  [ "$#" = 1 ] || die "usage: cli-sign-macos.sh <cli folder>"
  sign "$1"
fi
