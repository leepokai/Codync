#!/bin/bash
# A probe, never merged. looks.sh <round> ... : walks each round and leaves its pictures in $RUNNER_TEMP/looks
set -u
cd "$(dirname "$0")/.."
out="$RUNNER_TEMP/looks"
mkdir -p "$out" "$RUNNER_TEMP/app"
tar -C "$RUNNER_TEMP/app" -xf "$RUNNER_TEMP/ios-app.tar"
app=$(find "$RUNNER_TEMP/app" -maxdepth 1 -name '*.app' | head -1)
maestro=$(node tools/maestro-install.mjs | tail -1)
export MAESTRO_CLI_NO_ANALYTICS=1 MAESTRO_CLI_ANALYSIS_NOTIFICATION_DISABLED=true MAESTRO_DISABLE_UPDATE_CHECK=true MAESTRO_DRIVER_STARTUP_TIMEOUT=300000
bundle=com.pokai.Codync.ios.dev
read -ra ids < probe/story-rows.ids
open=''
walk() { # <flow> <letter> <film>
  local d
  d=$(mktemp -d)
  if [ -n "$3" ]; then
    xcrun simctl io "$open" recordVideo --codec h264 --force "$out/$2-$1.mp4" > "$d/film.log" 2>&1 &
    local film=$!
    sleep 2
  fi
  if "$maestro" --udid "$open" test --test-output-dir "$d/out" "probe/flows/$1.yaml" > "$d/log" 2>&1; then echo "$2 $1 walked"; else
    echo "$2 $1 FAILED"; grep -E 'FAILED|Assertion|not found|rror' "$d/log" | head -5
    xcrun simctl io "$open" screenshot "$out/$2-failed-$1.png" > /dev/null 2>&1
    # Whether the app fell over: its reports of the last hour, and whether it still runs.
    find ~/Library/Logs/DiagnosticReports -name '*odync*.ips' -mmin -60 -exec cp {} "$out/" \; 2> /dev/null
    xcrun simctl spawn "$open" launchctl list | grep -i codync | sed "s/^/$2 $1 runs: /"
  fi
  if [ -n "$3" ]; then kill -INT "$film"; wait "$film"; fi
  find "$d/out" -name '*.png' ! -name '*❌*' ! -name 'screenshot-*' | while read -r f; do cp "$f" "$out/$2-$(basename "$f")"; done
}
for round in "$@"; do
  IFS=: read -r letter device look size steps <<< "$round"
  name=$(sed -n "s/^$device=//p" probe/devices)
  mac="looks-$device"
  udid=$(xcrun simctl list devices | sed -n "s/^ *$mac (\([0-9A-F-]*\)).*/\1/p" | head -1)
  first=''
  if [ -z "$udid" ]; then udid=$(xcrun simctl create "$mac" "$name") || exit 1; first=1; fi
  if [ "$open" != "$udid" ]; then
    [ -n "$open" ] && xcrun simctl shutdown "$open"
    open=$udid
    xcrun simctl boot "$open"
    xcrun simctl bootstatus "$open" -b | tail -1
    for what in disable bootout; do xcrun simctl spawn "$open" launchctl "$what" user/foreground/com.apple.apsd || true; done
    xcrun simctl spawn "$open" defaults write com.apple.keyboard.preferences HardwareKeyboardLastSeen -bool false
    xcrun simctl install "$open" "$app"
  fi
  story=rows
  IFS=, read -ra todo <<< "$steps"
  case ${todo[0]} in story/*) story=${todo[0]#story/}; todo=("${todo[@]:1}") ;; esac
  tries=()
  case ${todo[0]} in with/*) IFS=+ read -ra names <<< "${todo[0]#with/}"; for one in "${names[@]}"; do tries+=("-try-$one" YES); done; todo=("${todo[@]:1}") ;; esac
  xcrun simctl terminate "$open" "$bundle" 2> /dev/null
  still=false
  case $size in *+still) still=true; size=${size%+still} ;; esac
  xcrun simctl spawn "$open" defaults write com.apple.Accessibility ReduceMotionEnabled -bool "$still"
  xcrun simctl ui "$open" content_size "$size"
  pins=()
  [ "$story" = rows ] && pins=("-pinnedWorkflows.${ids[0]}" '("flow-release","flow-triage")')
  start() {
    SIMCTL_CHILD_CODYNC_UI_STORY="$PWD/probe/story-$story.json" SIMCTL_CHILD_CODYNC_CLERK_PUBLISHABLE_KEY=none \
      xcrun simctl launch "$open" "$bundle" -AppleLanguages '(en)' -AppleLocale en -appearance "$look" -whatsNewSeen 9.0.0 -reviewInvitationOff true ${pins[@]+"${pins[@]}"} ${tries[@]+"${tries[@]}"}
  }
  start
  # Maestro puts its own driver on a simulator the first time, which can take minutes and bring the app to the back.
  if [ -n "$first" ]; then
    for try in 1 2 3; do "$maestro" --udid "$open" test probe/flows/warm.yaml > "$RUNNER_TEMP/warm.log" 2>&1 && break; echo "driver try $try"; tail -3 "$RUNNER_TEMP/warm.log"; done
    xcrun simctl terminate "$open" "$bundle" 2> /dev/null
    start
  fi
  sleep 8
  for step in "${todo[@]}"; do
    case $step in
      film/*) walk "${step#film/}" "$letter" film ;;
      tree/*) walk "${step#tree/}" "$letter" ''; "$maestro" --udid "$open" hierarchy > "$out/$letter-${step#tree/}.json" 2> /dev/null ;;
      *) walk "$step" "$letter" '' ;;
    esac
  done
  echo "round $letter done $(date +%H:%M)"
done
ls -la "$out"
