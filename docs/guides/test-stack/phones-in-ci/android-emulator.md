---
description: Read when CI's Android emulator boots slowly, can't launch the app, or a system dialog holds the focus.
---
# The Android emulator in CI

Every emulator is API 36 Google APIs (Pixel 7, 4 cores, 3 GB, `swangle`, no window, camera or audio), made fresh by `reactivecircus/android-emulator-runner`: booting it takes about 1.5 minutes, so no AVD snapshot is cached (the repository's Actions cache is near its 10 GB cap).

Until 2026-12-16 a shard's first flow often failed with "Unable to launch app" because adb dropped, not because of the app: adb reaches the emulator over vsock, and the guest's kernel (6.6) sends each 64 KB of it from one block of 128 KB, so when memory is in pieces, as it often is just after boot with over 1 GB free, adbd's write fails (`ENOMEM`) and it closes the connection. Maestro reads the app's whole APK that way as it launches it. The shards therefore keep 128 MB free (`vm.min_free_kbytes`) before the first flow; on the same runners, 80 fresh boots each way (2026-12-16), 8 first flows failed without it, each on such a write, and none with it, and the blocks of that size left at the lowest went from none to 251. Waiting for `adb get-state` would not help: it says `device` until the read starts.

## Dialogs that hold the focus

Before any test, both Android jobs run `tools/ci-android-no-error-dialog.sh`: on a slow runner the launcher can stop answering just after boot, and its "Pixel Launcher isn't responding" dialog then keeps the focus for the whole job, so the app can't read the clipboard ("application is not in focus") or get keys. On 2026-12-17 that failed 13 instrumented tests at once on `dev` (clipboard, typing, Back). `hide_error_dialogs` alone didn't stop it, because the dialog had already been decided on just before the setting landed. The connection can also drop in the first second after boot (`adb shell` exits 255 and prints nothing), so the script tries each call again, for 2 minutes at most. The script sets it, then closes any dialog still up (`CLOSE_SYSTEM_DIALOGS`) until `dumpsys activity processes` marks no app not responding or crashing; it fails the job when one still is after 2 minutes, or when adb can't read that list.
