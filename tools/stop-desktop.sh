#!/bin/bash
# Stop only the macOS executable in this bundle. A phone simulator can have the same process name.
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
processes=$(/bin/ps -axww -o pid=,comm=)
while read -r pid path; do
  [[ "$path" == "$exe" ]] || continue
  matches "$pid" || continue
  if ! kill -TERM "$pid" && matches "$pid"; then exit 1; fi
  for ((i=0; i<100; i++)); do
    matches "$pid" || break
    sleep 0.1
  done
  if matches "$pid"; then
    echo "Timed out stopping $exe (PID $pid)" >&2
    exit 1
  fi
done <<< "$processes"
