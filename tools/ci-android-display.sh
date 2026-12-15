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
    overlay() { # name, resource, value
      adb shell "cmd overlay fabricate --target android --name $1 android:string/$2 string '$3' && cmd overlay enable com.android.shell:$1 && cmd overlay set-priority com.android.shell:$1 highest"
    }
    adb root && adb wait-for-device
    # Android's own values for this phone (`cmd overlay lookup android android:string/<name>`), halved.
    overlay CodyncCutout config_mainBuiltInDisplayCutout 'M 253,34 a 17,17 0 1 0 34,0 17,17 0 1 0 -34,0 Z @left'
    overlay CodyncCutoutBounds config_mainBuiltInDisplayCutoutRectApproximation 'M 240,0 h 72 v 68 h -72 Z @left'
    adb unroot && adb wait-for-device
    # 68 px is the 52 dp of the full size (136 px there).
    for _ in $(seq 1 30); do
      bars=$(adb shell dumpsys window displays | grep -oE 'type=statusBars[^}]*frame=\[[0-9,]*\]\[[0-9,]*\]' | sort -u || true)
      case "$bars" in *'[0,0][540,68]'*) exit 0 ;; esac
      sleep 1 # sleep-ok: the poll interval of this loop, which exits the moment the status bar has its height.
    done
    echo "The emulator's status bar isn't 540 x 68 px: $bars" >&2
    exit 1
    ;;
  *)
    echo "Usage: $0 avd|cutout" >&2
    exit 2
    ;;
esac
