#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
site="$here/../../apps/site"
step="${1:-all}"
. "$here/../lib.sh"
package_limit_mb=48

case "$step" in
  all | build | deploy) ;;
  *) echo "usage: infra/site/deploy.sh [build|deploy]" >&2; exit 64 ;;
esac

check_package_size() {
  local package_mb
  package_mb=$(( $(du -sk "$here/dist" | cut -f1) / 1024 ))
  if [ "$package_mb" -gt "$package_limit_mb" ]; then
    echo "infra/site/dist is $package_mb MB, over the $package_limit_mb MB budget for Hexclave's 50 MB deploy cap. Largest files:" >&2
    find "$here/dist" -type f -size +400k -exec du -k {} + | sort -rn | awk 'NR <= 15' >&2
    exit 1
  fi
  echo "deploy package: $package_mb MB of $package_limit_mb MB"
}

if [ "$step" != deploy ]; then
  if [ -z "${GITHUB_TOKEN:-}${GH_TOKEN:-}" ] && command -v gh >/dev/null && gh_token=$(gh auth token 2>/dev/null); then
    export GITHUB_TOKEN="$gh_token"
  fi
  node --test "$site/server/test/"*.test.mjs
  SITE_URL=https://ardia.dev pnpm -C "$site" exec astro build
  rm -rf "$here/dist"
  mkdir -p "$here/dist/html"
  rsync -a --delete --exclude 'release-videos/*.mp4' --exclude 'demo/*.wasm' --exclude 'feature-clips/*.mp4' --exclude 'feature-clips/*.webp' "$site/dist/" "$here/dist/html/"
  check_package_size
fi
if [ "$step" != build ]; then
  rm -rf "$here/dist/server"
  mkdir -p "$here/dist/server"
  cp -R "$site/server/server.mjs" "$site/server/lib" "$site/server/core" "$here/dist/server/"
  check_package_size
  cd "$here"
  hexclave_deploy
fi
