#!/bin/sh
# CI's stand-in for a worktree sandbox, for tools/maestro-run.mjs: a debug host of its own in the data folder the
# runner looks in (~/.codync-dev-<checkout folder>), with the port written to sandbox.json. A CI runner only.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd -P)
home="$HOME/.codync-dev-$(basename "$root")"
port=19300
cloud="http://127.0.0.1:$((port + 20000))"
# The workflow's host job has built it already (android-e2e.yml, ios-e2e.yml); else it is built here.
[ -x "$root/host/target/debug/codync-host" ] || (cd "$root/host" && cargo build --locked)
mkdir -p "$home"
# tools/maestro-run.mjs runs flows only where the host refuses the agents installed on the computer, which this file
# says. A runner has none to refuse, and CODYNC_REFUSE_REAL_AGENTS would also stop the install agent-install.yaml taps.
: > "$home/refused-real-agents.log"
# As `npm run dev -- --cdp` starts a sandbox's host (apps/desktop/tools/dev.mjs): the credential key in the data folder
# (a Linux runner has no keyring), stand-in agent CLIs, always online, no usage read from real logins. And no cloud, so
# a run never registers a computer there: its address is this machine's own, where nothing listens but the stand-in of
# cloud-assistants.yaml (apps/maestro/cloud-assistants-setup.mjs), which turns the cloud on for that flow alone.
# What a Mac a person uses has and a runner lacks: a skill the agents bring from the home folder
# (extensions-login-profiles.yaml).
mkdir -p "$HOME/.agents/skills/ci-brought"
printf -- '---\nname: ci-brought\ndescription: A skill the agents bring by default\n---\n' > "$HOME/.agents/skills/ci-brought/SKILL.md"
# An agent's install (`npm install -g`) fails at once, with no global folder to write to, so agent-install.yaml sees it
# fail and nothing is installed; npx (connectors) still fetches.
# CODYNC_SCREEN_HELPER_UNVERIFIED: remote-screen.yaml connects the unsigned stand-in screen helper (host/src/screen/peer.rs).
# CODYNC_GROUPS_ACROSS: groups-across.yaml (docs/plans/remote-computers-and-groups/groups.md).
npm_config_prefix=/nonexistent/codync-ci \
CODYNC_HOME="$home" CODYNC_VAULT=folder CODYNC_CLOUD_URL="$cloud" CODYNC_PATH_FIRST="$root/host/tests/fixtures/bin" \
    CODYNC_SCREEN_HELPER_UNVERIFIED=1 CODYNC_GROUPS_ACROSS=1 \
    CODYNC_NET_PROBE="127.0.0.1:$port" CODYNC_DEFAULT_LOGIN_USAGE=off \
    nohup "$root/host/target/debug/codync-host" serve --port "$port" > "$home/host.log" 2>&1 &
for _ in $(seq 1 60); do
    if curl -sf "http://127.0.0.1:$port/health" > /dev/null; then
        curl -sSf -H "Authorization: Bearer $(cat "$home/token")" -H 'Content-Type: application/json' \
            -d '{"enabled":false}' "http://127.0.0.1:$port/api/setCloud" > /dev/null
        # With the worktree, as npm run dev writes it, so a sandbox run here after it still finds its own record, and the
        # cloud, which the host doesn't name while it is off.
        printf '{"port":%s,"worktree":"%s","cloudUrl":"%s"}\n' "$port" "$root" "$cloud" > "$home/sandbox.json"
        exit 0
    fi
    sleep 1 # sleep-ok: the poll interval of this loop, which exits the moment /health answers.
done
cat "$home/host.log"
exit 1
