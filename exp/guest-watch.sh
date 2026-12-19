# Runs as root in the guest, away from adb: each big block the kernel could not give, each write that failed for memory,
# and what memory and its reserve look like over time.
T=/sys/kernel/tracing; O=/data/local/tmp/watch
mkdir -p $O; uname -r > $O/uname
mkdir -p $T/instances/adbdrop; I=$T/instances/adbdrop
echo boot > $I/trace_clock
echo 'order >= 4 && pfn == 0xffffffffffffffff' > $I/events/kmem/mm_page_alloc/filter && echo 1 > $I/events/kmem/mm_page_alloc/enable
echo 'ret == -12' > $I/events/raw_syscalls/sys_exit/filter && echo 1 > $I/events/raw_syscalls/sys_exit/enable
cat $I/trace_pipe > $O/trace &
# sleep-ok: the sampling interval of a watch that runs until the emulator ends.
while :; do echo "$(cut -d' ' -f1 /proc/uptime) $(date +%s.%N) min_free=$(cat /proc/sys/vm/min_free_kbytes) wsf=$(cat /proc/sys/vm/watermark_scale_factor) $(grep -h MemFree /proc/meminfo) | $(tr -s ' ' < /proc/buddyinfo | cut -d' ' -f4- | tr '\n' '|')"; sleep 0.3; done > $O/buddy
