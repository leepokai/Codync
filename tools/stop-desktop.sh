#!/bin/bash
# Stop only the macOS executable in this bundle. A phone simulator can have the same process name.
# It is asked to quit; only one that macOS paused, which can't, is force-closed. One that is merely slow never is.
# install-dev-mac-mini.sh sends this file over SSH by itself, so it can't call another file of the repository.
set -euo pipefail
app=${1:?Pass the absolute path to Codync Dev.app or Codync.app}
case "$app" in
  /*/'Codync Dev.app'|/*/Codync.app) ;;
  *) echo "Expected an absolute Codync desktop bundle path" >&2; exit 2 ;;
esac
name=${app##*/}
exe="$app/Contents/MacOS/${name%.app}"

# macOS ps comm reports the executable path without its arguments.
matches() {
  [[ $(/bin/ps -ww -p "$1" -o comm=) == "$exe" ]]
}

# Sends the signal; true once the app is gone, within ten seconds.
ends_on() {
  local signal=$1 pid=$2
  if ! kill "-$signal" "$pid" && matches "$pid"; then exit 1; fi
  for ((i=0; i<100; i++)); do
    matches "$pid" || return 0
    sleep 0.1
  done
  ! matches "$pid"
}

give_up() {
  echo "Timed out stopping $exe (PID $1)" >&2
  exit 1
}

# Out of memory and swap, macOS pauses open apps until someone resumes or force-closes them. A paused app never gets to
# handle TERM, and ps shows it as any idle one: only the kernel's own flag tells (sys/proc_info.h).
paused() {
  python3 -I -c '
import ctypes, sys
PROC_PIDTBSDINFO, PROC_FLAG_PA_SUSP = 3, 0x1000
info = (ctypes.c_uint32 * 34)()  # struct proc_bsdinfo, whose first field is the flags
size = ctypes.sizeof(info)
libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
read = libproc.proc_pidinfo(int(sys.argv[1]), PROC_PIDTBSDINFO, ctypes.c_uint64(0), info, size)
sys.exit(0 if read == size and info[0] & PROC_FLAG_PA_SUSP else 1)
' "$1"
}

processes=$(/bin/ps -axww -o pid=,comm=)
while read -r pid path; do
  [[ "$path" == "$exe" ]] || continue
  matches "$pid" || continue
  ends_on TERM "$pid" && continue
  paused "$pid" || give_up "$pid"
  # Asked again: by now the PID may be another program's, and the app gone.
  matches "$pid" || continue
  ends_on KILL "$pid" || give_up "$pid"
  echo "macOS had paused $exe (PID $pid) for lack of memory: force-closed it"
done <<< "$processes"
