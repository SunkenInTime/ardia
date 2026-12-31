#!/usr/bin/env bash
# Usage: scripts/release/cli-check-build.sh <out dir> <version>
#   Checks what plugins/cli/build.sh <out dir> left for this host's platform: the ardia command says <version>, the
#   addon (not on Windows) and esbuild are there, no Python, plugin.json carries <version>, both tarballs match their
#   .sha256 and the plugin tarball lists cleanly with no symbolic or hard links. On Windows, where ARDIA_CLI_PLATFORM
#   names windows-x64 or windows-arm64, also: both .exe files are built for that CPU, both tarballs hold them under one
#   top folder with no links, the packed plugin.json runs bin/ardia.exe, and the command runs a script and leaves no
#   session behind. Appends a size line to $GITHUB_STEP_SUMMARY when it is set.
set -euo pipefail

case "${1:-}" in ''|-h|--help) sed -n '2,8s/^# \{0,1\}//p' "$0"; exit 0 ;; esac
out=$(cd "$1" && pwd)
version=$2
suffix=
die() { echo "::error::cli-check-build: $*" >&2; exit 1; }
case $(uname -s)-$(uname -m) in
  Darwin-arm64) platform=macos-arm64 ;;
  Linux-x86_64) platform=linux-x64 ;;
  Linux-aarch64|Linux-arm64) platform=linux-arm64 ;;
  MINGW*|MSYS*)
    suffix=.exe
    platform=${ARDIA_CLI_PLATFORM:-}
    case $platform in
      windows-x64) machine=8664 ;;
      windows-arm64) machine=aa64 ;;
      *) echo "Set ARDIA_CLI_PLATFORM to windows-x64 or windows-arm64, got '$platform'" >&2; exit 64 ;;
    esac ;;
  *) echo "Unsupported host: $(uname -s) $(uname -m)" >&2; exit 64 ;;
esac
packed="$out/cli-plugin-$version-$platform.tar.gz"
standalone="$out/ardia-cli-$version-$platform.tar.gz"

check_machine() {
  local header actual
  header=$(od -An -tu4 -j60 -N4 "$1" | tr -d '[:space:]')
  actual=$(od -An -tx1 -j"$header" -N6 "$1" | tr -d '[:space:]')
  [ "$actual" = "50450000${machine:2:2}${machine:0:2}" ] || die "$1 isn't a Windows program for $platform"
}

check_windows_tarball() {
  local archive=$1 top=$2 names links file outside
  names=$(tar -tzf "$archive")
  links=$(tar -tvzf "$archive" | grep -c '^[lh]' || true)
  [ "$links" = 0 ] || die "${archive##*/} has $links links"
  outside=$(awk -v top="$top" '$0 != top && index($0, top "/") != 1' <<<"$names")
  [ -z "$outside" ] || die "${archive##*/} has files outside $top/"
  ! grep -Eq '(^|/)\.\.(/|$)' <<<"$names" || die "${archive##*/} has a path with .."
  for file in bin/ardia.exe libexec/esbuild.exe; do
    grep -Fxq "$top/$file" <<<"$names" || die "${archive##*/} has no $top/$file"
    cmp -s "$out/cli/$file" <(tar -xzOf "$archive" "$top/$file") || die "${archive##*/} packs another $file than the one checked"
  done
}

check_windows_manifest() {
  tar -xzOf "$packed" cli/plugin.json | VERSION="$version" node -e '
    const manifest = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
    const programs = manifest.contributes?.programs;
    const runs = Array.isArray(programs) && programs.length === 1 && programs[0].name === "ardia" && programs[0].path === "bin/ardia.exe";
    if (manifest.manifest !== 3 || manifest.id !== "cli" || manifest.version !== process.env.VERSION || !runs) process.exitCode = 1;
  ' || die "the packed plugin.json isn't manifest 3 cli $version running bin/ardia.exe"
}

smoke_windows() {
  local result left browse=(browse --ws ws://127.0.0.1:1/devtools/browser/unused --session release-smoke)
  smoke=$(mktemp -d "$out/.cli-smoke.XXXXXX")
  trap 'rm -rf "$smoke"' EXIT
  export ARDIA_DATA_DIR="$smoke" ARDIA_CLI_HOME="$smoke/cli-home" ARDIA_TELEMETRY=off
  "$out/cli/bin/ardia.exe" computer refresh
  result=$("$out/cli/bin/ardia.exe" "${browse[@]}" script -e 'return 1 + 1')
  grep -Fxq 2 <<<"${result//$'\r'/}" || die "ardia browse script answered '$result', not 2"
  "$out/cli/bin/ardia.exe" "${browse[@]}" close
  for _ in 1 2 3 4 5; do
    left=$(compgen -G "$smoke/Browse/*.json" || true)
    [ -n "$left" ] || return 0
    sleep 1
  done
  die "the browse session left files behind: $left"
}

test "$("$out/cli/bin/ardia$suffix" --version)" = "ardia $version"
test "$("$out/cli/libexec/esbuild$suffix" --version)" = 0.28.2
test ! -e "$out/cli/python"
grep -q "\"version\": \"$version\"" "$out/cli/plugin.json"
for archive in "$packed" "$standalone"; do
  [ -f "$archive" ] || die "${archive##*/} is missing"
  [ -f "$archive.sha256" ] || die "${archive##*/}.sha256 is missing"
done
(cd "$out" && { command -v sha256sum >/dev/null && sha256sum -c ./*.sha256 || shasum -a 256 -c ./*.sha256; })
listing=$(tar -tvzf "$packed")
links=$(grep -c '^[lh]' <<<"$listing" || true)
[ "$links" = 0 ] || { echo "::error::the plugin folder has $links links: Ardia refuses them"; exit 1; }
if [ -z "$suffix" ]; then
  test -f "$out/cli/bin/ardia-libc.so"
else
  check_machine "$out/cli/bin/ardia.exe"
  check_machine "$out/cli/libexec/esbuild.exe"
  check_windows_tarball "$packed" cli
  check_windows_tarball "$standalone" "ardia-cli-$version"
  check_windows_manifest
  smoke_windows
fi
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  echo "- $platform: $(du -sh "$out/cli" | cut -f1) folder, bin/ardia$suffix $(wc -c < "$out/cli/bin/ardia$suffix") bytes, plugin tarball $(wc -c < "$packed") bytes" >> "$GITHUB_STEP_SUMMARY"
fi
