#!/bin/bash
# Round 4: the same in the app as it was before the fix (159fdf9633, built by run 53159693011), where the step goes wrong.
set -euo pipefail
mkdir -p "$RUNNER_TEMP/old/app"
tar -C "$RUNNER_TEMP/old/app" -xf "$RUNNER_TEMP/old/ios-app.tar"
python3 probe/voiceover.py before "$(find "$RUNNER_TEMP/old/app" -maxdepth 1 -name '*.app' | head -1)" && echo "PROBE the old app does it right too" || echo "PROBE the old app goes wrong, as the review said"
