#!/usr/bin/env bash
# Pairs the booted phone, signed out, with the host tools/ci-e2e-host.sh started, so the flows past the welcome screen
# have a computer. No account and no secret, so it runs for fork PRs too. The app must be installed.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
export CODYNC_HOME
CODYNC_HOME="$HOME/.codync-dev-$(basename "$root")"
pair() {
  # The flow asks the host for the link right before it types it (signed-out-pairing.js), so
  # every try has a fresh one.
  local status=0
  node "$root/tools/maestro-run.mjs" --flows signed-out-pairing.yaml || status=1
  return "$status"
}

# Twice more with a new code when it fails: nothing else can run unpaired. When Maestro's driver didn't come up,
# maestro-run.mjs boots the simulator again before returning, so the next try starts on a working one.
pair || pair || pair
