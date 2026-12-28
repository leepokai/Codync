#!/usr/bin/env bash
# Use the developer's alternate Mac mini SSH alias for this install only.
set -euo pipefail
cd "$(dirname "$0")/.."

usage() { echo 'Usage: tools/install-dev-hy2.sh [--check]'; }
if (( $# > 1 )); then usage >&2; exit 2; fi
case ${1-} in
  -h|--help) usage; exit 0 ;;
  ''|--check) ;;
  *) usage >&2; exit 2 ;;
esac

# Check before starting any build or replacing the local app.
tools/install-dev-mac-mini.sh --hy2 --check
if [[ ${1-} != --check ]]; then
  exec tools/install-dev.sh --hy2
fi
