#!/usr/bin/env bash
# Fresh boots in the order android-e2e.yml's shards take (<arm>: prod, or late with the reserve set after the cutout),
# until one flow fails or the time is up. Says whether adb dropped, and keeps the kernel's side of a failed boot.
set -uo pipefail
export ANDROID_AVD_HOME="$HOME/.android/avd"; mkdir -p "$ANDROID_AVD_HOME"
pkg="system-images;android-36;google_apis;x86_64"
tools/ci-e2e-host.sh
adb kill-server; ADB_TRACE=transport,adb adb start-server; adblog="/tmp/adb.$(id -u).log"
reserve() { adb shell su 0 sysctl -w vm.min_free_kbytes=131072; }
n=0
while [ "$SECONDS" -lt $((MINUTES * 60)) ]; do
  n=$((n + 1)); out="$OUT/$n-$ARM"; mkdir -p "$out"; : > "$out/state"
  echo no | "$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager" create avd --force -n test -k "$pkg" -d pixel_7 > /dev/null
  printf 'hw.cpu.ncore=4\nhw.ramSize=3072M\n' >> "$ANDROID_AVD_HOME/test.avd/config.ini"
  tools/ci-android-display.sh avd
  "$ANDROID_HOME/emulator/emulator" -port 5554 -avd test -no-window -gpu swangle_indirect -noaudio -no-boot-anim -no-snapshot -camera-back none -camera-front none > "$out/emulator.log" 2>&1 &
  up=
  # sleep-ok: the poll interval of a boot check, as android-emulator-runner's.
  for _ in $(seq 150); do [ "$(timeout 5 adb -s emulator-5554 shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && up=1 && break; sleep 2; done
  if [ -z "$up" ]; then echo "$n-$ARM: NO BOOT"; pkill -9 -f qemu-system; continue; fi
  echo "boot $(date +%s.%N)" > "$out/times"; mark=$(wc -l < "$adblog")
  adb push exp/guest-watch.sh /data/local/tmp/ > /dev/null
  adb shell 'su 0 setsid nohup sh /data/local/tmp/guest-watch.sh > /data/local/tmp/watch.log 2>&1 < /dev/null &'
  adb shell input keyevent 82
  for s in window_animation_scale transition_animation_scale animator_duration_scale; do adb shell settings put global $s 0.0; done
  tools/ci-android-no-error-dialog.sh
  [ "$ARM" = prod ] && reserve
  tools/ci-android-display.sh cutout || echo CUTOUT FAILED
  [ "$ARM" = late ] && reserve
  adb install "$APK" > /dev/null; echo "installed $(date +%s.%N)" >> "$out/times"
  adb logcat > "$out/logcat.txt" 2>&1 & log=$!
  timeout 300 node tools/maestro-run.mjs --ci --state clearing --flows "$FLOW" --results "$out/results.jsonl" > "$out/maestro.txt" 2>&1
  echo "done $(date +%s.%N)" >> "$out/times"
  adb shell su 0 tar -cf - -C /data/local/tmp watch watch.log > "$out/watch.tar" 2>/dev/null
  kill "$log" 2>/dev/null
  tail -n +"$mark" "$adblog" > "$out/adb.log"
  values=$(tar -xOf "$out/watch.tar" watch/buddy | grep -oE 'min_free=[0-9]+' | uniq -c | tr -s ' \n' ' ')
  oom=$(tar -xOf "$out/watch.tar" watch/trace | grep -c 'sys_exit.*NR 1 = -12')
  blocks=$(tar -xOf "$out/watch.tar" watch/trace | grep -c mm_page_alloc)
  drops=$(grep -c 'connection terminated' "$out/adb.log")
  ok=$(grep -c '"ok":true' "$out/results.jsonl" 2>/dev/null)
  echo "BOOT $n-$ARM ok=$ok drops=$drops enomem_writes=$oom big_blocks_refused=$blocks reserve:$values"
  timeout 20 adb emu kill; timeout 20 tail --pid="$(pgrep -f qemu-system | head -1)" -f /dev/null 2>/dev/null; pkill -9 -f qemu-system
  if [ "$ok" = 0 ] || [ "$drops" != 0 ] || [ "$oom" != 0 ]; then echo "CAUGHT on boot $n"; gzip "$out"/*.log "$out/logcat.txt"; break; fi
  rm -f "$out"/{adb.log,logcat.txt,emulator.log}
done
