#!/bin/sh
set -eu

case ${ARDIA_CLI_PLATFORM:-} in
  windows-x64|windows-arm64) echo "$ARDIA_CLI_PLATFORM" ;;
  '')
    case ${PROCESSOR_ARCHITEW6432:-${PROCESSOR_ARCHITECTURE:-$(uname -m)}} in
      ARM64|arm64|aarch64) echo windows-arm64 ;;
      AMD64|amd64|x86_64|x64) echo windows-x64 ;;
      *) echo "Unsupported Windows architecture" >&2; exit 64 ;;
    esac ;;
  *) echo "Unexpected Windows target: $ARDIA_CLI_PLATFORM" >&2; exit 64 ;;
esac
