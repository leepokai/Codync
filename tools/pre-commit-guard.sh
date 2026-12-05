#!/bin/sh
# Result cache and a one-at-a-time queue for .githooks/pre-commit. The hook sources this file.
# `sh tools/pre-commit-guard.sh hold` takes the queue lock and keeps it until stdin closes.
set -eu

# Seconds a later pre-commit waits for the one already running in this repository.
precommit_queue_wait() {
    printf '%s\n' "${PRECOMMIT_QUEUE_WAIT:-5400}"
}

precommit_common_dir() {
    git rev-parse --path-format=absolute --git-common-dir
}

# Last successes, one file per check, under the common git directory (not a committed path).
precommit_result_dir() {
    printf '%s\n' "$(precommit_common_dir)/precommit-results"
}

# Key for one check: the command text, the scripts that run it, and the staged blobs of its paths.
# No path means the whole index. The same key is a hit only after that check succeeded.
# Script bytes are fed straight into the hash. NUL bytes stay in the temp file, not in a shell variable.
precommit_check_key() {
    precommit_key_cmd=$1
    shift
    precommit_key_repo=$(git rev-parse --show-toplevel)
    # git's status is checked on its own. A pipeline would hide it, and pipefail is not POSIX sh.
    precommit_key_list=$(mktemp)
    if [ "$#" -eq 0 ]; then
        git ls-files -s -z > "$precommit_key_list" || {
            rm -f "$precommit_key_list"
            return 1
        }
    else
        git ls-files -s -z -- "$@" > "$precommit_key_list" || {
            rm -f "$precommit_key_list"
            return 1
        }
    fi
    precommit_key_hash=$(
        {
            printf '%s\0' "$precommit_key_cmd"
            for precommit_stamp_file in "$precommit_key_repo/.githooks/pre-commit" "$precommit_key_repo/tools/pre-commit-guard.sh"; do
                if [ -f "$precommit_stamp_file" ]; then
                    printf '%s\0' "$precommit_stamp_file"
                    cat "$precommit_stamp_file"
                    printf '\0'
                fi
            done
            cat "$precommit_key_list"
        } | if command -v shasum >/dev/null 2>&1; then
            shasum -a 256
        else
            sha256sum
        fi | awk 'NR==1 { print $1 }'
    ) || {
        rm -f "$precommit_key_list"
        return 1
    }
    rm -f "$precommit_key_list"
    printf '%s\n' "$precommit_key_hash"
}

precommit_cache_hit() {
    precommit_cache_file=$(precommit_result_dir)/$1
    [ -f "$precommit_cache_file" ] && [ "$(cat "$precommit_cache_file")" = "$2" ]
}

precommit_cache_store() {
    precommit_cache_dir=$(precommit_result_dir)
    mkdir -p "$precommit_cache_dir"
    precommit_cache_tmp=$(mktemp "$precommit_cache_dir/.tmp.XXXXXX")
    printf '%s\n' "$2" > "$precommit_cache_tmp"
    mv -f "$precommit_cache_tmp" "$precommit_cache_dir/$1"
}

# Drop a success for this key only. A failure of different inputs leaves the other success in place.
precommit_cache_drop() {
    precommit_cache_file=$(precommit_result_dir)/$1
    if [ -f "$precommit_cache_file" ] && [ "$(cat "$precommit_cache_file")" = "$2" ]; then
        rm -f "$precommit_cache_file"
    fi
}

# Return 0 when this check can be skipped. Return 1 when the caller has to run it.
precommit_reuse() {
    if precommit_cache_hit "$1" "$2"; then
        echo "Skipping $3 (same staged files and command as the last successful run)."
        return 0
    fi
    return 1
}

# Run a check. A success is remembered; a failure is not, and it removes a success stored for this same key.
# The status is saved in the else branch: an if with no else reports 0 when its command failed.
precommit_finish() {
    precommit_finish_id=$1
    precommit_finish_key=$2
    shift 2
    if "$@"; then
        precommit_cache_store "$precommit_finish_id" "$precommit_finish_key"
        return 0
    else
        precommit_finish_status=$?
        precommit_cache_drop "$precommit_finish_id" "$precommit_finish_key"
        exit "$precommit_finish_status"
    fi
}

precommit_queue_held=
precommit_queue_pid=

# Close the holder's stdin side. The kernel then drops the flock, including after a kill -9 of this process
# (its file descriptors close, the holder sees EOF and exits).
precommit_queue_release() {
    [ -n "${precommit_queue_held:-}" ] || return 0
    precommit_queue_held=
    exec 9>&-
    if [ -n "${precommit_queue_pid:-}" ]; then
        wait "$precommit_queue_pid" 2>/dev/null || true
        precommit_queue_pid=
    fi
}

# One pre-commit at a time for this repository (the common git dir, so every worktree shares it).
# A child process holds the flock so the lock disappears if that process exits. This process keeps a
# write end of a fifo open; when it exits, the child reads EOF, exits, and the kernel releases the lock.
precommit_queue_acquire() {
    [ -n "${precommit_queue_held:-}" ] && return 0
    precommit_q_wait=$(precommit_queue_wait)
    precommit_q_repo=$(git rev-parse --show-toplevel)
    precommit_q_lock=$(precommit_common_dir)/precommit-queue.lock
    precommit_q_dir=$(mktemp -d "${TMPDIR:-/tmp}/precommit-queue.XXXXXX")
    mkfifo "$precommit_q_dir/life"
    mkfifo "$precommit_q_dir/status"
    # Read-write open does not block, and it keeps a writer alive until this process closes fd 9.
    exec 9<>"$precommit_q_dir/life"
    # The program is the heredoc. "-" reads it from stdin; the rest is @ARGV. The child holds the lock.
    # Close fd 9 in the child. It would otherwise inherit this shell's write end and never see EOF.
    perl - "$precommit_q_wait" "$precommit_q_lock" "$precommit_q_dir/life" "$precommit_q_dir/status" 9>&- <<'PERL' &
use Fcntl qw(:flock);
my ($wait, $lock, $life, $status) = @ARGV;
open my $st, ">", $status or die "status: $!\n";
select $st; $| = 1; select STDOUT;
sub note {
    my ($text) = @_;
    my $path = $ENV{PRECOMMIT_LOCK_STATUS};
    return if !defined $path || $path eq "";
    open my $sf, ">", $path or die "lock status: $!\n";
    print $sf $text;
    close $sf;
}
open my $hold, "<", $life or die "life: $!\n";
open my $lf, ">>", $lock or do { print $st "err open lock: $!\n"; close $st; exit 1 };
note("attempting\n");
my $deadline = time + $wait;
my $got = 0;
while (!$got) {
    if (flock($lf, LOCK_EX | LOCK_NB)) { $got = 1; last }
    if (time >= $deadline) {
        print $st "timeout\n";
        close $st;
        exit 2;
    }
    select(undef, undef, undef, 0.05);
}
note("acquired $$\n");
print $st "ok\n";
close $st;
1 while sysread($hold, my $buf, 4096);
exit 0;
PERL
    precommit_queue_pid=$!
    precommit_queue_held=1
    precommit_q_line=$(cat "$precommit_q_dir/status" || true)
    rm -rf "$precommit_q_dir"
    case $precommit_q_line in
        ok) return 0 ;;
        timeout)
            precommit_queue_release
            printf '%s\n' "Another pre-commit in this repository ($precommit_q_repo) is still running after ${precommit_q_wait}s, so this one stopped waiting instead of starting its checks as well." >&2
            exit 1
            ;;
        *)
            precommit_queue_release
            printf '%s\n' "Could not take this repository's pre-commit lock${precommit_q_line:+: $precommit_q_line}" >&2
            exit 1
            ;;
    esac
}

precommit_guard_main() {
    case ${1:-} in
        hold)
            precommit_queue_acquire
            printf 'ready %s\n' "$precommit_queue_pid"
            # Stdin closing is the release. A failed read is that close, not an error.
            read -r _ || true
            precommit_queue_release
            ;;
        *)
            echo "usage: pre-commit-guard.sh hold" >&2
            exit 2
            ;;
    esac
}

case ${0##*/} in
    pre-commit-guard.sh) precommit_guard_main "$@" ;;
esac
