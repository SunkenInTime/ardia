#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
step="${1:-all}"
. "$here/../lib.sh"

case "$step" in
  all | build | deploy) ;;
  *) echo "usage: infra/dashboard/deploy.sh [build|deploy]" >&2; exit 64 ;;
esac

if [ "$step" != deploy ]; then
  build_app_tar "$here" "$here/../.."
fi
if [ "$step" != build ]; then
  cd "$here"
  hexclave_deploy
fi
