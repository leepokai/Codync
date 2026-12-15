#!/usr/bin/env bash
# The Android instrumented suite (apps/android/app/src/androidTest) on CI's emulator (.github/workflows/android-e2e.yml),
# from the APKs the build job made: `am instrument`, as apps/android/README.md runs it, since Gradle's connected run
# would build them again. The Live* suites skip themselves without the arguments that point them at a fixture host, and
# the tests tools/ci-android-instrumented-skip.txt lists are left out (it says why).
# Usage: tools/ci-android-instrumented.sh <app.apk> <test.apk> <output file>
set -euo pipefail
app=$1 tests=$2 out=$3

# boot_completed can be 1 while the package service still refuses the first install, with an empty
# reason (`adb: failed to install …:`). The same APK installs on the Maestro shards. A real
# INSTALL_FAILED_* is the APK, so that fails at once.
install_apk() {
  local apk=$1 try output
  for try in 1 2 3; do
    if output=$(adb install -r -g "$apk" 2>&1); then
      printf '%s\n' "$output"
      return 0
    fi
    printf '%s\n' "$output" >&2
    if printf '%s' "$output" | grep -q 'INSTALL_FAILED_' || [ "$try" -eq 3 ]; then
      return 1
    fi
    # sleep-ok: the back-off before retrying an install the just-booted package service refused.
    sleep 10
  done
}
install_apk "$app"
install_apk "$tests"
skip=$(awk -v pkg=com.codync.android '!/^#/ && NF { printf "%s%s.%s", (n++ ? "," : ""), pkg, $1 }' "$(dirname "$0")/ci-android-instrumented-skip.txt")
# `am instrument` exits 0 whatever the tests did: the summary line says. "OK (n tests)" only when every test passed.
adb shell am instrument -w ${skip:+-e notClass "$skip"} com.pokai.Codync.android.dev.test/androidx.test.runner.AndroidJUnitRunner | tee "$out"
grep -qE '^OK \([0-9]+ tests?\)' "$out"
