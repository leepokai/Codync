#!/usr/bin/env bash
# Halves the resolution of the Maestro shards' emulator (.github/workflows/android-e2e.yml): a Pixel 7 at 540 × 1200 and
# 210 dpi instead of 1080 × 2400 and 420, the same size in dp, so the app lays out the same on a quarter of the pixels. A
# runner has no GPU: at the full size one frame took the CPU about 1.2 s (docs/guides/test-stack/phones-in-ci.md#speed-of-cis-phones).
#
#   tools/ci-android-display.sh avd <name>   before the emulator starts: the screen's size, in that AVD's settings
#   tools/ci-android-display.sh cutout       once it runs: the camera cutout, and with it the status bar's height
set -euo pipefail

# Android knows the Pixel 7's cutout in pixels, so on half of them it and the status bar would be twice as tall and push
# the app down. Without the device's name the emulator sets no cutout (it did so some time after the boot, over ours).
avd() {
  local config="$HOME/.android/avd/$1.avd/config.ini"
  sed -i -E '/^hw\.(lcd\.(width|height|density)|device\.[a-z0-9]+) *=/d' "$config"
  printf 'hw.lcd.width=540\nhw.lcd.height=1200\nhw.lcd.density=210\n' >> "$config"
}

frames() { adb shell dumpsys window displays | grep -oE 'type=(statusBars|displayCutout) [^}]*frame=[^ ]*' | sort -u; }

# 68 px is the 52 dp of the full size (136 px there).
halved() {
  local now
  now=$(frames) || return 1
  [[ $now == *'type=statusBars frame=[0,0][540,68]'* && $now == *'type=displayCutout frame=[0,0][540,68]'* ]]
}

# An overlay of one of Android's strings, made as root, which adb's shell may become on a Google APIs image.
overlay() { # name, resource, value
  adb shell "su 0 cmd overlay fabricate --target android --name $1 android:string/$2 string '$3' && cmd overlay enable com.android.shell:$1"
}

cutout() {
  # The Pixel 7's own values (`cmd overlay lookup android android:string/<name>` on one), halved.
  overlay CodyncCutout config_mainBuiltInDisplayCutout 'M 253,34 a 17,17 0 1 0 34,0 17,17 0 1 0 -34,0 Z @left'
  overlay CodyncCutoutBounds config_mainBuiltInDisplayCutoutRectApproximation 'M 240,0 h 72 v 68 h -72 Z @left'
  for _ in 1 2 3 4 5; do
    for _ in $(seq 1 20); do
      if halved; then return; fi
      sleep 1 # sleep-ok: the poll interval of this loop, which ends the moment the status bar has its height.
    done
    # On a busy phone the status bar can keep the height it had: started again, it works it out afresh.
    adb shell su 0 killall com.android.systemui || true
  done
  echo "The emulator's status bar and cutout aren't 68 px tall:" >&2
  frames >&2
  exit 1
}

case "${1:-}" in
  avd) avd "${2:?}" ;;
  cutout) cutout ;;
  *)
    echo "Usage: $0 avd <name>|cutout" >&2
    exit 2
    ;;
esac
