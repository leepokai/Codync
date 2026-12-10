#!/bin/sh
# CI's stand-in for a worktree sandbox, for tools/maestro-run.mjs: a debug host of its own in the data folder the
# runner looks in (~/.codync-dev-<checkout folder>), with the port written to sandbox.json. A CI runner only.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd -P)
home="$HOME/.codync-dev-$(basename "$root")"
port=19300
(cd "$root/host" && cargo build --locked)
mkdir -p "$home"
CODYNC_HOME="$home" nohup "$root/host/target/debug/codync-host" serve --port "$port" > "$home/host.log" 2>&1 &
for _ in $(seq 1 60); do
    if curl -sf "http://127.0.0.1:$port/health" > /dev/null; then
        printf '{"port":%s}\n' "$port" > "$home/sandbox.json"
        exit 0
    fi
    sleep 1
done
cat "$home/host.log"
exit 1
