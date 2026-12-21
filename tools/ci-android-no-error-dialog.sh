#!/usr/bin/env bash
# Leaves CI's freshly booted emulator (.github/workflows/android-e2e.yml) with no error dialog over the app under test.
# A slow runner's launcher often stops answering right after boot (the emulator runner's own unlock key, `input keyevent
# 82`, took 22 s on 2026-12-17), and Android's "Pixel Launcher isn't responding" then holds the window focus for the
# whole job: the app can't read the clipboard ("application is not in focus") and gets no keys, so every test that needs
# either fails. hide_error_dialogs stops new dialogs (Android then closes a stuck app itself), but one already decided
# on still opens, so this also waits until no app is stuck, closing what is up, before any test starts.
set -euo pipefail
deadline=$((SECONDS + 120))
# `adb shell`, again when it fails: in the first second after boot the connection can drop, and adb then exits 255 with
# nothing printed. That ended this script, and with it the job, before any test ran (2 of 3 red runs on 2026-12-17).
device() {
  until adb shell "$@"; do
    if [ "$SECONDS" -ge "$deadline" ]; then
      echo "adb shell $1 still fails after 2 minutes." >&2
      return 1
    fi
    echo "adb shell $1 failed; trying again." >&2
    sleep 1 # sleep-ok: the poll interval of this loop, which ends the moment the device answers.
  done
}
device settings put global hide_error_dialogs 1
# Sets $stuck to the stuck apps' lines of the process dump. Run outside $(...), so a device that stays away ends the script
# (set -e) instead of reading as "no app stuck".
read_stuck_apps() {
  local dump
  dump=$(device dumpsys activity processes)
  stuck=$(grep -E 'mNotResponding=true|mCrashing=true' <<< "$dump" || true)
}
while true; do
  read_stuck_apps
  [ -z "$stuck" ] && break
  if [ "$SECONDS" -ge "$deadline" ]; then
    echo "An app still isn't responding after 2 minutes:" >&2
    echo "$stuck" >&2
    exit 1
  fi
  echo "Closing an error dialog: an app isn't responding."
  device am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS > /dev/null
  sleep 1 # sleep-ok: the poll interval of this loop, which ends the moment no app is stuck.
done
