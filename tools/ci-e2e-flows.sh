#!/usr/bin/env bash
# One CI phone's run (.github/workflows/android-e2e.yml): the flows that clear the app's state, then pairing with the
# host tools/ci-e2e-host.sh started, then the flows that need that computer. Takes tools/maestro-run.mjs's choice of
# flows (--flows, --tags, --all, --shard).
set -euo pipefail
cd "$(dirname "$0")/.."
# The project folders some flows take: one git repository with agent settings and a commit, which a worktree starts from,
# and another inside it.
PROJECT_DIR=$(mktemp -d)
ADD_DIR="$PROJECT_DIR/added-repo"
git init -q "$PROJECT_DIR"
git -C "$PROJECT_DIR" -c user.name=e2e -c user.email=e2e@localhost commit -q --allow-empty -m "Start"
git init -q "$ADD_DIR"
echo "# Project rules" > "$PROJECT_DIR/CLAUDE.md"
mkdir "$PROJECT_DIR/.codex"
touch "$PROJECT_DIR/.codex/config.toml"
for skill in animate animate-expo apple-design ask-sonner release write-swift; do mkdir -p "$PROJECT_DIR/.claude/skills/$skill"; done
export PROJECT_DIR ADD_DIR
run() { node tools/maestro-run.mjs --ci --retries 1 "$@"; }
if [ "$(uname)" = Darwin ]; then
  # Apple ends a virtual machine's push connection at once and the simulator opens the next, over ten a second, each with
  # lines in its log: a third of what the machine did (docs/guides/test-stack/phones-in-ci.md). No flow waits for a real
  # push. Off, it stays off when the simulator is booted again; where that fails, the flows are only slower.
  for what in disable bootout; do xcrun simctl spawn booted launchctl "$what" user/foreground/com.apple.apsd || true; done
  # The app's stacks whenever Maestro's driver stops answering (main thread busy).
  tools/ci-ios-hang-samples.sh &
  sampler=$!
  trap 'kill "$sampler" 2>/dev/null' EXIT
fi
# On a Linux runner, the biggest processes whenever memory runs low, into the job log: a runner that runs out of memory
# is stopped with nothing in its artifacts (an agent the host started once took 11 GB within a minute).
if [ "$(uname)" = Linux ] && [ -n "${CI:-}" ]; then
  # sleep-ok: the sampling interval of a check that runs until the job ends.
  while sleep 10; do
    available=$(awk '/^MemAvailable:/ {print int($2 / 1024)}' /proc/meminfo)
    if [ "$available" -lt 2048 ]; then
      echo "Memory low: ${available} MB available. Biggest processes (RSS KB, pid, parent, command):"
      ps -eo rss=,pid=,ppid=,args= --sort=-rss | awk 'NR <= 5 {print substr($0, 1, 200)}'
    fi
  done &
  # Ended with the script: still running, it would hold the step open until the job times out.
  watcher=$!
  trap 'kill "$watcher" 2>/dev/null' EXIT
fi
status=0
run --state clearing "$@" || status=1
# Unpaired, the rest can't run: each still gets a line in the job summary, saying why.
if tools/ci-e2e-pair.sh; then
  # The iPhone simulator's ActivityKit deadlocks the app's main thread once the flows pile up Live Activities (every flow
  # after that fails on "main thread busy"), and no flow looks at one: the app's own switch goes off.
  if [ "$(uname)" = Darwin ]; then
    app=com.pokai.Codync.ios.dev
    data=$(xcrun simctl get_app_container booted "$app" data)
    xcrun simctl terminate booted "$app" || true
    xcrun simctl spawn booted defaults write "$data/Library/Preferences/$app" liveActivitiesEnabled -bool NO
  fi
  run --state keeping "$@" || status=1
else
  run --state keeping --not-run "pairing the phone with the host failed" "$@" || true
  status=1
fi
exit "$status"
