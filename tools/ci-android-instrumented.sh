#!/usr/bin/env bash
# The Android instrumented suite (apps/android/app/src/androidTest) on CI's emulator (.github/workflows/android-e2e.yml),
# from the APKs the build job made: `am instrument`, as apps/android/README.md runs it, since Gradle's connected run
# would build them again. The Live* suites skip themselves without the arguments that point them at a fixture host, and
# the tests tools/ci-android-instrumented-skip.txt lists are left out (it says why).
# Usage: tools/ci-android-instrumented.sh <app.apk> <test.apk> <output file> [Class,Class#method: these alone]
set -euo pipefail
app=$1 tests=$2 out=$3 only=${4:-}
# `adb install`, again when adb got no answer from the emulator: in the first seconds after boot that ended the job before
# any test ran (dev on 2026-12-22, the 2.67.0 release on 2026-12-30). adb then can't reach the device, or ends in "failed
# to install <apk>: " with nothing where the reason goes. An empty reason says only that adb never got the install's
# result, not that the connection dropped: the APK may have been refused, be installed already, or never have been handled.
# Installing again is right in all three: `adb install -r` can be repeated, an APK that is really refused gives its reason
# the next time (INSTALL_FAILED_...) and fails at once, and no test runs before both APKs are installed.
install_apk() {
  local said tries=60
  until said=$(adb install -r -g "$1" 2>&1); do
    echo "$said" >&2
    case "$said" in
      *"failed to install $1: "?*) return 1 ;; # the device answered, whatever words are in it
      *"failed to install $1: " | *"connect error for "* | *"device offline"* | *"no devices/emulators found"* | *"device '"*"' not found"*) ;;
      *) return 1 ;;
    esac
    tries=$((tries - 1))
    if [ "$tries" -eq 0 ]; then
      echo "Still no answer from the emulator after 2 minutes." >&2
      return 1
    fi
    echo "No answer from the emulator; installing again." >&2
    sleep 2 # sleep-ok: the poll interval of this loop, which ends the moment the emulator answers.
  done
  echo "$said"
}
install_apk "$app"
install_apk "$tests"
skip=$(awk -v pkg=com.codync.android '!/^#/ && NF { printf "%s%s.%s", (n++ ? "," : ""), pkg, $1 }' "$(dirname "$0")/ci-android-instrumented-skip.txt")
# `am instrument` exits 0 whatever the tests did: the summary line says. "OK (n tests)" only when every test passed.
[ -z "$only" ] || only=com.codync.android.${only//,/,com.codync.android.}
adb shell am instrument -w ${skip:+-e notClass "$skip"} ${only:+-e class "$only"} com.pokai.Codync.android.dev.test/androidx.test.runner.AndroidJUnitRunner | tee "$out"
grep -qE '^OK \([0-9]+ tests?\)' "$out"
