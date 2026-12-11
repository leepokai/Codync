#!/bin/sh
# CI's stand-in for a worktree sandbox, for tools/maestro-run.mjs: a debug host of its own in the data folder the
# runner looks in (~/.codync-dev-<checkout folder>), with the port written to sandbox.json. A CI runner only.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd -P)
home="$HOME/.codync-dev-$(basename "$root")"
port=19300
# The workflow's host job may have built it already (Linux); else it is built here (the iPhone job).
[ -x "$root/host/target/debug/codync-host" ] || (cd "$root/host" && cargo build --locked)
mkdir -p "$home"
# As `npm run dev -- --cdp` starts a sandbox's host (apps/desktop/tools/dev.mjs): the credential key in the data folder
# (a Linux runner has no keyring), stand-in agent CLIs, always online, no usage read from real logins. And no cloud, so
# a run never registers a computer there.
CODYNC_HOME="$home" CODYNC_VAULT=folder CODYNC_CLOUD=off CODYNC_PATH_FIRST="$root/host/tests/fixtures/bin" \
    CODYNC_NET_PROBE="127.0.0.1:$port" CODYNC_DEFAULT_LOGIN_USAGE=off \
    nohup "$root/host/target/debug/codync-host" serve --port "$port" > "$home/host.log" 2>&1 &
for _ in $(seq 1 60); do
    if curl -sf "http://127.0.0.1:$port/health" > /dev/null; then
        # With the worktree, as npm run dev writes it, so a sandbox run here after it still finds its own record.
        printf '{"port":%s,"worktree":"%s"}\n' "$port" "$root" > "$home/sandbox.json"
        exit 0
    fi
    sleep 1
done
cat "$home/host.log"
exit 1
