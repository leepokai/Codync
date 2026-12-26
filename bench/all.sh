#!/bin/bash
# all.sh PORT DBS...: each binary on a fresh copy of each database
set -u; P=$1; shift
for d in "$@"; do for b in before after; do
  rm -rf t; mkdir t; cp $d.db t/codync.db; sync; [ -w /proc/sys/vm/drop_caches ] && echo 3 > /proc/sys/vm/drop_caches
  echo -n "$d $b: "; python3 bench/run.py "$PWD/$b$EXE" "$PWD/t" $P 900; tail -3 t/out.log | cut -c1-200 | grep -i error
done; done
exit 0
