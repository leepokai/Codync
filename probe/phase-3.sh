#!/bin/bash
# Round 3: VoiceOver's Move down and Move up in the open list, in the app of the branch's head.
set -euo pipefail
xcrun --sdk iphonesimulator clang -arch arm64 -mios-simulator-version-min=26.0 -dynamiclib -fobjc-arc -Wno-objc-method-access \
  -framework UIKit -framework Foundation probe/reach.m -o "$RUNNER_TEMP/reach.dylib"
codesign -f -s - "$RUNNER_TEMP/reach.dylib"
python3 probe/voiceover.py new "$(cat "$RUNNER_TEMP/app-path")"
