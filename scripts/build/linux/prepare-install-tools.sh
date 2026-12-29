#!/usr/bin/env bash
set -euo pipefail
usage='usage: scripts/build/linux/prepare-install-tools.sh ENGINE IMAGE NAME MOUNT FAMILY

Installs the install tests'"'"' tools for FAMILY (rpm or flatpak) in a new container
NAME of IMAGE with ENGINE (docker or podman), running install-test-deps.sh with
the package cache MOUNT. The caller commits and removes the container.
After ARDIA_PREPARE_TOOLS_LIMIT seconds (default 600) it stops waiting, prints the
processes still running in the container and the end of the tool log, and fails.'

[ $# = 5 ] || { echo "$usage" >&2; exit 64; }
engine=$1 image=$2 name=$3 mount=$4 family=$5
limit=${ARDIA_PREPARE_TOOLS_LIMIT:-600}
here=$(cd "$(dirname "$0")" && pwd -P)

rc=0
timeout -s KILL "$limit" "$engine" run --name "$name" -e ARDIA_DNF_CACHE_HIT -v "$mount" \
  -v "$here/install-test-deps.sh:/deps.sh:ro" "$image" bash /deps.sh "$family" || rc=$?
if (( rc == 137 && SECONDS + 1 >= limit )); then
  echo "FAIL installing the $family test tools in $image timed out after ${SECONDS}s"
  echo "-- processes in $name"
  timeout -s KILL 10 "$engine" top "$name" -eo pid,etime,args 2>&1 || true
  echo "-- end of /tmp/tools.log in $name"
  timeout -s KILL 10 "$engine" cp "$name:/tmp/tools.log" - | tar -xOf - | tail -n 40 || true
fi
exit "$rc"
