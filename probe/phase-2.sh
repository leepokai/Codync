#!/bin/bash
# Round 2: the flows of the open list, as CI runs them, from the newest head of the branch.
set -uo pipefail
git fetch -q --depth 1 https://github.com/leepokai/Codync.git feat/site-shows-the-drawer
echo "flows of $(git rev-parse FETCH_HEAD)" | tee "$OUT/flows-of.txt"
git checkout -q FETCH_HEAD -- apps/maestro
status=0
tools/ci-e2e-flows.sh --flows auto-order.yaml,hidden-section.yaml --results "$OUT/maestro-results.jsonl" || status=1
cat "$OUT/maestro-results.jsonl"
mkdir -p "$OUT/tests"
cp -R "$HOME/.maestro/tests/." "$OUT/tests/"
# The phone's own log is 80 MB a flow: only what says how a drag went.
find "$OUT/tests" -name device-simulator.log | while read -r log; do
  grep -E "DragUI|Dragging|UICMILifecycle|touch down|contact .* presence" "$log" | grep -v takePotentialDrop > "$log.drag.txt"
  grep takePotentialDrop "$log" | grep DestinationConnection | sed -E 's/0x[0-9a-f]+//' | awk '{t=$2; $1=""; $2=""; if ($0 != last) {print t, $0; last=$0}}' > "$log.drop.txt"
  rm "$log"
done
cp "$HOME"/.codync-dev-*/host.log "$OUT/" || true
exit "$status"
