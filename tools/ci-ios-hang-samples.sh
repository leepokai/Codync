#!/bin/sh
# While CI's iPhone flows run (tools/ci-e2e-flows.sh on macOS), samples the simulator's Codync Dev whenever Maestro's
# driver stops answering, so a "process main thread busy for 30.0s" failure comes with the app's stacks: when the newest
# ~/.maestro/tests/*/maestro.log hasn't grown for 15 seconds (Maestro logs every half second while it waits on the
# screen) the app is sampled for 5 seconds into ~/.maestro/tests/hangs/, which the job uploads. At most 20 samples.
set -u
out="$HOME/.maestro/tests/hangs"
mkdir -p "$out"
taken=0
last_size=-1
still=0
while [ "$taken" -lt 20 ]; do
    sleep 5 # sleep-ok: the watchdog's sampling interval; it waits for no state.
    log=$(ls -t "$HOME"/.maestro/tests/*/maestro.log 2>/dev/null | head -1)
    [ -n "$log" ] || continue
    size=$(wc -c < "$log")
    if [ "$size" -ne "$last_size" ]; then
        last_size=$size
        still=0
        continue
    fi
    still=$((still + 5))
    # Only while Maestro runs: between runs (a setup script starting) the log rests by right.
    [ "$still" -eq 15 ] && pgrep -f '[m]aestro.cli' > /dev/null || continue
    pid=$(pgrep -f '[/]data/Containers/Bundle/Application/.*/Codync Dev' | head -1)
    [ -n "$pid" ] || continue
    taken=$((taken + 1))
    file="$out/$(date -u +%H%M%S)-$(basename "$(dirname "$log")").txt"
    sample "$pid" 5 -file "$file" > /dev/null 2>&1 || echo "couldn't sample the app ($pid)" > "$file"
done
