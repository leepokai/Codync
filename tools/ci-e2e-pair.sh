#!/usr/bin/env bash
# Pairs the booted phone, signed out, with the host tools/ci-e2e-host.sh started, so the flows past the welcome screen
# have a computer. No account and no secret, so it runs for fork PRs too. The app must be installed.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
export CODYNC_HOME
CODYNC_HOME="$HOME/.codync-dev-$(basename "$root")"
host="$root/host/target/debug/codync-host"
port=19300
PAIRING_URL=$("$host" pair --port "$port" --json | jq -r .pairingUrl)
export PAIRING_URL
# A computer in no account asks before a phone comes in: answer as soon as the phone does.
(
  until code=$("$host" access --port "$port" list | grep -oE 'code [0-9]{6}' | head -1 | cut -d' ' -f2) &&
    "$host" access --port "$port" approve "$code" --phone-only; do
    sleep 2
  done
) &
approver=$!
trap 'kill "$approver" 2>/dev/null || true' EXIT
node "$root/tools/maestro-run.mjs" --flows signed-out-pairing.yaml
