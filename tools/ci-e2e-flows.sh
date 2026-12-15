#!/usr/bin/env bash
# One CI phone's run (.github/workflows/android-e2e.yml): the flows that clear the app's state, then pairing with the
# host tools/ci-e2e-host.sh started, then the flows that need that computer. Takes tools/maestro-run.mjs's choice of
# flows (--tags, --all, --shard).
set -euo pipefail
cd "$(dirname "$0")/.."
# The project folders some flows take: one git repository with agent settings, and another inside it.
PROJECT_DIR=$(mktemp -d)
ADD_DIR="$PROJECT_DIR/added-repo"
git init -q "$PROJECT_DIR"
git init -q "$ADD_DIR"
echo "# Project rules" > "$PROJECT_DIR/CLAUDE.md"
mkdir "$PROJECT_DIR/.codex"
touch "$PROJECT_DIR/.codex/config.toml"
for skill in animate animate-expo apple-design ask-sonner release write-swift; do mkdir -p "$PROJECT_DIR/.claude/skills/$skill"; done
export PROJECT_DIR ADD_DIR
run() { node tools/maestro-run.mjs --ci --retries 1 "$@"; }
# On the iPhone's runner, the app's stacks whenever Maestro's driver stops answering (main thread busy).
if [ "$(uname)" = Darwin ]; then
  tools/ci-ios-hang-samples.sh &
  sampler=$!
  trap 'kill "$sampler" 2>/dev/null' EXIT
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
