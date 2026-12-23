---
description: Read before you add a line to `host.log`, or when you need more from it than it says.
---

# Host logging

`host.log` (in the data folder: `~/.codync/host.log`, Codync Dev `~/.codync-dev/host.log`; the Linux systemd service
logs to the journal instead, `journalctl --user -u codync-host`) is what a user sends when
something went wrong, so it holds the lines that explain a decision, not a running record. Trends across users come
from PostHog events ([usage analytics](../features/analytics.md)), not from logs.

## Levels

| Level | What goes there | Builds |
|---|---|---|
| `error` / `warn` | Something failed or needs someone. A failure retried every few seconds (relay reconnect, screen helper accept) warns once per streak (a screen session's failed `tune` once per session), the retries are `debug`; slow retries (cloud registration backing off to 30 min, the 5-min cloud state poll) warn each time | all |
| `info` | Low-frequency decisions and lifecycle: why an agent was kept or stopped, why fallback switched agents, a connection that went down and came back, a screen session's end summary, one line per turn (`turn usage`) | all |
| `debug` | Anything per tick, per frame, per poll, per message, or repeated in a retry loop: the 5-s `screen stats`, each relay reconnect attempt, mDNS and vault-key retries, queued network letters | dev builds |

A repeated sequence collapses to one `info`/`warn` line with counts, the detail at `debug`: the relay logs
`relay connection failed` (warn) or `relay connection closed` once when the connection drops, each further
attempt at `debug`, and `relay ready` with `attempts` and `down_secs` once it is back. A remote screen session logs
`screen stats` every 5 s at `debug` and one `screen session ended` line at `info` carrying the same fields as
`remote_screen_finished` (path, median RTT, loss, average fps, smallest and largest frame, seconds degraded).

## Filter

`host/src/logging.rs` sets the default: `codync_host`, `codync_agent` and `codync_network` at `debug` in dev builds
(`CODYNC_ENV` other than `main`: local `cargo build`, Codync Dev, worktree sandboxes) and at `info` in production.
`RUST_LOG` replaces it rather than adding to it: a crate it doesn't name logs nothing, so name them all
(`RUST_LOG=codync_host=debug,codync_agent=info,codync_network=info` on a production host, add `,agent=debug` for an
agent's stderr). The keeper uses the same filter.

## Rotation

At start, and every 10 minutes while the host runs (`logging::rotate_loop`), a `host.log` over 10 MB is copied to
`host.log.1` (replacing the older one) and emptied in place: the service (launchd, `codync-hostw` on Windows, the dev
app) holds it open as stdout in append mode, so a rename would leave the host writing to the old file. A restart never
wipes the evidence of what happened before it.
