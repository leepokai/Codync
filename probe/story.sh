#!/bin/bash
# A probe, never merged: the ways apps/ios-screenshots/Screenshots.swift takes to the threads, walked on the made-up story,
# and the pictures of them in light and dark. After the flows: the story wipes the app's settings.
set -u
cd "$(dirname "$0")/.."
out="$HOME/.maestro/tests/story"
mkdir -p "$out"
open=$(node tools/ios-simulator.mjs start | tail -1)
maestro=$(node tools/maestro-install.mjs | tail -1)
export MAESTRO_CLI_NO_ANALYTICS=1 MAESTRO_CLI_ANALYSIS_NOTIFICATION_DISABLED=true MAESTRO_DISABLE_UPDATE_CHECK=true MAESTRO_DRIVER_STARTUP_TIMEOUT=300000
bundle=com.pokai.Codync.ios.dev
failed=0
walk() { # <light|dark> <flow>
  local try d ok
  for try in 1 2; do
    xcrun simctl terminate "$open" "$bundle" 2> /dev/null
    SIMCTL_CHILD_CODYNC_UI_STORY="$PWD/docs/reference/fixtures/ui-story.json" SIMCTL_CHILD_CODYNC_CLERK_PUBLISHABLE_KEY=none \
      xcrun simctl launch "$open" "$bundle" -AppleLanguages '(en)' -AppleLocale en_US -appearance "$1" -whatsNewSeen 9.0.0 -reviewInvitationOff true
    sleep 8
    d=$(mktemp -d)
    if "$maestro" --udid "$open" test --test-output-dir "$d/out" "probe/$2.yaml" > "$d/log" 2>&1; then ok=1; else ok=0; fi
    cp "$d/log" "$out/$1-$2-$try.log"
    find "$d/out" -name '*.png' ! -name '*❌*' ! -name 'screenshot-*' | while read -r f; do cp "$f" "$out/$1-$(basename "$f")"; done
    if [ "$ok" = 1 ]; then echo "story $1 $2 WALKED (try $try)"; return; fi
    echo "story $1 $2 FAILED (try $try)"
    tail -40 "$d/log"
    xcrun simctl io "$open" screenshot "$out/$1-$2-failed-$try.png" > /dev/null 2>&1
  done
  failed=1
}
for flow in new list states words browser; do walk light "$flow"; done
walk dark looks
ls -la "$out"
exit "$failed"
