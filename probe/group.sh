#!/usr/bin/env bash
# A probe, never merged: more flows on the phone that tools/ci-e2e-flows.sh has paired.
#   probe/group.sh <retries> <flow.yaml,flow.yaml,...>
set -euo pipefail
cd "$(dirname "$0")/.."
PROJECT_DIR=$(mktemp -d)
ADD_DIR="$PROJECT_DIR/added-repo"
git init -q "$PROJECT_DIR"
git -C "$PROJECT_DIR" -c user.name=e2e -c user.email=e2e@localhost commit -q --allow-empty -m "Start"
git init -q "$ADD_DIR"
export PROJECT_DIR ADD_DIR
node tools/maestro-run.mjs --ci --retries "$1" --state keeping --flows "$2" --results "$RUNNER_TEMP/maestro-results.jsonl"
