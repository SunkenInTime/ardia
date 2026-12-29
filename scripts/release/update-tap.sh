#!/usr/bin/env bash
set -euo pipefail

version="${1:?usage: update-tap.sh <version> [--dry-run]}"
dry=0
[ "${2:-}" = --dry-run ] && dry=1
here="$(cd "$(dirname "$0")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
. "$root/scripts/lib/releases.sh"
tap="ardia-browser/homebrew-tap"
die() { echo "error: $*" >&2; exit 1; }

case "$(channel_of "$version")" in
  stable) cask="Casks/ardia.rb" ;;
  nightly) cask="Casks/ardia@nightly.rb" ;;
esac

arm_dmg="Ardia-$version.dmg"
intel_dmg="Ardia-$version-x86_64.dmg"
sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{ print $1 }'
  else
    shasum -a 256 "$1" | awk '{ print $1 }'
  fi
}
work="$(mktemp -d "${TMPDIR:-/tmp}/ac-tap.XXXXXX")"
trap 'rm -rf "$work"' EXIT
if ! assets="$(gh release view "v$version" -R "$REPO" --json assets \
  -q '.assets[] | "\(.name) \(.digest // "")"' 2>"$work/gh.err")"; then
  grep -q "release not found" "$work/gh.err" || die "couldn't read v$version's release on $REPO: $(cat "$work/gh.err")"
  assets=""
fi
listed() { awk -v name="$1" '$1 == name { found = 1 } END { exit !found }' <<<"$assets"; }
published_sum() {
  local digest
  digest="$(awk -v name="$1" '$1 == name { print $2; exit }' <<<"$assets")"
  printf '%s' "${digest#sha256:}"
}
checked_sum() {
  local name="$1" file="${RELEASE_DIST:-$2}/$1" published local_sum="" sum
  published="$(published_sum "$name")"
  if [ -f "$file" ]; then
    local_sum="$(sha256_file "$file")" && [[ "$local_sum" =~ ^[0-9a-f]{64}$ ]] || die "couldn't hash $file"
  fi
  [ -z "$published" ] || [ -z "$local_sum" ] || [ "$published" = "$local_sum" ] \
    || die "the published $name ($published) isn't $file ($local_sum)"
  sum="${published:-$local_sum}"
  [ -z "$sum" ] || [[ "$sum" =~ ^[0-9a-f]{64}$ ]] || die "$name's sha256 on v$version's release isn't 64 hex digits: $sum"
  printf '%s' "$sum"
}

for name in "$arm_dmg" "$intel_dmg"; do
  ! listed "$name" || [ -n "$(published_sum "$name")" ] \
    || die "GitHub lists $name on v$version without a sha256 digest yet: run update-tap.sh $version again once it has one"
done
[ -n "$(published_sum "$arm_dmg")" ] || [ "$dry" = 1 ] || die "v$version's release has no $arm_dmg yet: publish it first"
arm_sum="$(checked_sum "$arm_dmg" "$root/dist/$version")"
[ -n "$arm_sum" ] || die "no $arm_dmg on v$version's release or in ${RELEASE_DIST:-$root/dist/$version}"
intel_sum="$(checked_sum "$intel_dmg" "$root/dist/$version-x86_64")"
if [ -z "$(published_sum "$intel_dmg")" ] && [ "$dry" = 0 ]; then
  [ "$(mac_arch)" != x86_64 ] || die "v$version's release has no $intel_dmg, which the Intel publish uploads first: publish it, then run update-tap.sh $version again"
  [ -z "$intel_sum" ] || echo "note: $intel_dmg isn't on v$version's release yet, so $cask stays Apple Silicon only until the Intel publish runs this again"
  intel_sum=""
fi

git clone -q --depth 1 "https://github.com/$tap.git" "$work/tap"
file="$work/tap/$cask"
[ -f "$file" ] || die "$tap has no $cask"
current="$(sed -n 's/^  version "\(.*\)"$/\1/p' "$file")"
[ -n "$current" ] || die "can't read the version in $tap's $cask"

awk -v version="$version" -v arm="$arm_sum" -v intel="$intel_sum" '
  in_arch { in_arch = /,$/; drop_blank = !in_arch; next }
  /^  arch / { in_arch = /,$/; drop_blank = !in_arch; next }
  drop_blank && /^$/ { drop_blank = 0; next }
  { drop_blank = 0 }
  in_sha256 { in_sha256 = /,$/; next }
  /^  sha256 / { in_sha256 = /,$/; next }
  /^  depends_on arch: :arm64$/ { next }
  /^  version "/ {
    if (intel != "") print "  arch intel: \"-x86_64\"\n"
    print "  version \"" version "\""
    if (intel != "") print "  sha256 arm:   \"" arm "\",\n         intel: \"" intel "\""
    else print "  sha256 \"" arm "\""
    next
  }
  /^  url "/ && (start = index($0, "/Ardia-#{version}")) {
    rest = substr($0, start + 17)
    if (index(rest, "#{arch}") == 1) rest = substr(rest, 8)
    if (index(rest, ".dmg\"") == 1) $0 = substr($0, 1, start + 16) (intel != "" ? "#{arch}" : "") rest
  }
  /^  depends_on macos: / && intel == "" { print "  depends_on arch: :arm64" }
  { print }
' "$file" > "$work/cask.rb"

lines() { grep -cxF -- "$1" "$work/cask.rb" || true; }
containing() { grep -cF -- "$1" "$work/cask.rb" || true; }
expect() { [ "$2" = "$3" ] || die "$tap's $cask isn't laid out as expected: $1 (got $2, expected $3)"; }
expect "version lines" "$(lines "  version \"$version\"")" 1
expect "sha256 stanzas" "$(containing "sha256 ")" 1
if [ -n "$intel_sum" ]; then
  expect "arch stanzas" "$(lines '  arch intel: "-x86_64"')" 1
  expect "arm sha256 lines" "$(lines "  sha256 arm:   \"$arm_sum\",")" 1
  expect "intel sha256 lines" "$(lines "         intel: \"$intel_sum\"")" 1
  expect "per-arch DMG urls" "$(containing '/Ardia-#{version}#{arch}.dmg"')" 1
  expect "depends_on arch lines" "$(containing "depends_on arch:")" 0
else
  expect "sha256 lines" "$(lines "  sha256 \"$arm_sum\"")" 1
  expect "Apple Silicon DMG urls" "$(containing '/Ardia-#{version}.dmg"')" 1
  expect "arch references" "$(containing '#{arch}')" 0
  expect "arch stanzas" "$(grep -c '^  arch ' "$work/cask.rb" || true)" 0
  expect "depends_on arch lines" "$(lines "  depends_on arch: :arm64")" 1
fi

summary="sha256 $arm_sum${intel_sum:+, Intel sha256 $intel_sum}"
if cmp -s "$file" "$work/cask.rb"; then
  echo "PASS  $tap's $cask is already $version ($summary)"
  exit 0
fi
if [ "$(printf '%s\n%s\n' "$current" "$version" | sort -V | tail -1)" != "$version" ]; then
  if [ "$(mac_arch)" = x86_64 ]; then
    echo "note: $tap's $cask is at $current, newer than $version: an Intel publish (ARDIA_ARCH=x86_64) leaves it alone"
    exit 0
  fi
  die "$tap's $cask is at $current, newer than $version"
fi

mv "$work/cask.rb" "$file"
git -C "$work/tap" --no-pager diff -- "$cask"
if [ "$dry" = 1 ]; then
  echo "dry run: $tap not pushed"
  exit 0
fi
git -C "$work/tap" commit -q -m "$(basename "$cask" .rb) $version" -- "$cask"
git -C "$work/tap" push -q origin HEAD:main
echo "PASS  $tap's $cask is $version ($summary)"
