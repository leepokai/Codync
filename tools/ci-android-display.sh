#!/usr/bin/env bash
# Halves the resolution of the Maestro shards' emulator (.github/workflows/android-e2e.yml): a Pixel 7 at 540 × 1200 and
# 210 dpi instead of 1080 × 2400 and 420, the same size in dp, so the app lays out the same on a quarter of the pixels. A
# runner has no GPU: at the full size one frame took the CPU about 1.2 s (docs/guides/test-stack.md#phones-in-ci).
#
#   tools/ci-android-display.sh avd      before the emulator starts: the screen's size, in the AVD's settings
#   tools/ci-android-display.sh cutout   once it runs: the camera cutout, which Android's Pixel 7 gives in pixels, so on
#                                        half of them it and the status bar would be twice as tall, and push the app down
set -euo pipefail

case "${1:-}" in
  avd)
    config="$HOME/.android/avd/test.avd/config.ini" # The AVD android-emulator-runner makes.
    sed -i -E '/^hw\.lcd\.(width|height|density) *=/d' "$config"
    printf 'hw.lcd.width=540\nhw.lcd.height=1200\nhw.lcd.density=210\n' >> "$config"
    ;;
  cutout)
    pixel=com.android.internal.emulation.pixel_7
    until_true() { # what it waits for, then the command that says so
      for _ in $(seq 1 120); do
        if "${@:2}"; then return; fi
        sleep 1 # sleep-ok: the poll interval of this loop, which ends the moment the command succeeds.
      done
      echo "The emulator never had $1:" >&2
      adb shell "cmd overlay list android; dumpsys window displays | grep -oE 'type=(statusBars|displayCutout) [^}]*'" >&2
      exit 1
    }
    enabled() { adb shell cmd overlay list android | grep -qF "[x] $pixel"; }
    # 68 px is the 52 dp of the full size (136 px there).
    halved() {
      local frames
      frames=$(adb shell dumpsys window displays)
      grep -qE 'type=statusBars [^}]*frame=\[0,0\]\[540,68\]' <<< "$frames" && grep -qE 'type=displayCutout [^}]*frame=\[0,0\]\[540,68\]' <<< "$frames"
    }
    overlay() { # name, resource, value; as root, which adb's shell may become on a Google APIs image
      adb shell "su 0 cmd overlay fabricate --target android --name $1 android:string/$2 string '$3' && cmd overlay enable com.android.shell:$1"
    }
    # The emulator turns its phone's overlay on a moment after the boot, and the last one turned on wins.
    until_true "its Pixel 7 overlay" enabled
    adb shell cmd overlay disable "$pixel"
    # That overlay's own values (`cmd overlay lookup android android:string/<name>`), halved.
    overlay CodyncCutout config_mainBuiltInDisplayCutout 'M 253,34 a 17,17 0 1 0 34,0 17,17 0 1 0 -34,0 Z @left'
    overlay CodyncCutoutBounds config_mainBuiltInDisplayCutoutRectApproximation 'M 240,0 h 72 v 68 h -72 Z @left'
    until_true "a status bar and a cutout 68 px tall" halved
    ;;
  *)
    echo "Usage: $0 avd|cutout" >&2
    exit 2
    ;;
esac
