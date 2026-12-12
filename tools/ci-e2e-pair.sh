#!/usr/bin/env bash
# Pairs the booted phone, signed out, with the host tools/ci-e2e-host.sh started, so the flows past the welcome screen
# have a computer. No account and no secret, so it runs for fork PRs too. The app must be installed.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
export CODYNC_HOME
CODYNC_HOME="$HOME/.codync-dev-$(basename "$root")"
host="$root/host/target/debug/codync-host"
# The port tools/ci-e2e-host.sh (or a worktree's sandbox) wrote.
port=$(jq -r .port "$CODYNC_HOME/sandbox.json")
pair() {
  # The flow asks the host for the link right before it types it (signed-out-pairing.js): a link is good for 2 minutes,
  # and on a busy runner the screens before it took longer.
  # A computer in no account asks before a phone comes in. Answer as a person would, not at once: the flow first checks
  # the phone shows what to compare, which is gone the moment the computer says yes (it waits 90 seconds).
  (
    until code=$("$host" access --port "$port" list | grep -oE 'code [0-9]{6}' | head -1 | cut -d' ' -f2); do
      sleep 2
    done
    sleep 20
    "$host" access --port "$port" approve "$code" --phone-only
  ) &
  approver=$!
  local status=0
  node "$root/tools/maestro-run.mjs" --flows signed-out-pairing.yaml || status=1
  kill "$approver" 2>/dev/null || true
  return "$status"
}

# Twice more with a new code when it fails: nothing else can run unpaired. When Maestro's driver didn't come up,
# maestro-run.mjs boots the simulator again before returning, so the next try starts on a working one.
pair || pair || pair
