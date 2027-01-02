---
description: Read before you change how a host without the desktop app updates itself on Linux or macOS, or when one doesn't update or roll back.
---

# Standalone hosts on Linux and macOS

```sh
codync-host update --check
codync-host update
codync-host update --status --json
codync-host update --auto on
codync-host update --auto off
```

It goes to the port this user's host last started on ([the port](../../architecture/connections/on-one-computer.md#the-port));
`--port` names another. When another user's program has that port, the update of an installed service
stops and says so. `--force` explicitly allows a manual
update to interrupt bots. Stop a manually launched host before replacing it.
Automatic updates are on by default (`--auto off` turns them off) for a release
binary that the installed background service runs; Homebrew and app-bundled hosts
update through their owners. They check daily, when an update would
[cut nothing off](../updates.md#what-an-update-waits-for); failures are reported in update status.

The TUI's action
list (`^k`) has **Check for updates**, which reports the result in the status line.
The API operations `hostUpdateStatus`, `checkHostUpdate` and `setHostAutomaticUpdates`
require a local connection, including an SSH tunnel.

`installHostUpdate` is also open to paired devices: it's what a client's **Update now**
calls when a computer is too old for it, and what **Update** on the computer's Codync row
calls: in the phones' Computer management, and on the desktop's Computers page for SSH
computers (and this computer on Linux; on macOS and Windows this computer's Codync is the app,
on its Updates page). That row compares `hello.version` with `hello.latestVersion`, the latest
release `update::release_watch` looks up at start and every 6 hours (a failed lookup is tried
again after 1, 5, 25, then every 30 minutes), and `checkHostUpdate` records too. It's null on
development builds, until a lookup succeeds, on Windows (no host update manifests), and on a
Homebrew host, which `brew` updates; then the row shows only the version. Otherwise it says
*Up to date* or *Version 2.29.0 is available.*, and next to **Update** also *Bots and threads won't be
interrupted.* when `hello.keepsWork` is true: its bots' agents run under shims, so a turn running when the
host restarts goes on, and an idle agent keeps what it runs in the background ([agent shim](../../architecture/agent-shim.md); macOS and Linux from 2.56.0). The
desktop's own Updates page (this computer's `hello`) and the TUI's check say the same. `hello.canUpdate` says whether it can work there:
a release host the installed service runs, or one the desktop app bundles while that app is
open (it polls `/health?app=true` every 5 seconds; `canUpdate` needs a poll in the last 15).
Both cases are decided in one place, `update::route`. A standalone host schedules the
updater above. An app-bundled host can't replace itself, so it records the request and
reports it as `updateRequested` (when, in ms) in its loopback `/health` for ten minutes; the
desktop app downloads its release and restarts into it in the background once a restart would cut
nothing off (`apps/desktop/src/main/updates.ts`). While one would, the host refuses unless the call passes
`force`, and says what is in the way: the bot, or the thread by its title. The TUI keeps **Check for updates** only: it runs on the computer
or reaches it through `ssh -L`, so `codync-host update` there is the direct fix.

Installed services schedule the updater as an independent launchd job or systemd
user unit, so stopping the daemon does not kill its updater. The CLI returns after
scheduling; inspect progress with `--status`. A lock prevents concurrent updates.
The updater verifies the manifest's Ed25519 signature, platform, stable version,
URL, archive size and SHA-256 before extracting only the host executable.

It stages beside the installed executable, keeps a rollback copy, stops the old
service, atomically replaces the binary and starts the service with its existing
configuration. Health must report the expected version, binary fingerprint and
computer identity within 30 seconds, or within 30 seconds of the last time the new
host said it is still starting (20 minutes at most). Only the first process that says so
(`process` in its answer) gets longer: when it ends and the service starts another, the
updater waits 30 seconds from its last answer. Startup failure restores and restarts the
previous binary. Data is preserved; this is binary rollback, not database rollback
or recovery from power loss during installation.

### A large database

The new host brings the database up to date before it serves (`Store::take_over`), which reads most of it once: about
a gigabyte takes seconds on an SSD and can take minutes on a slow disk. An updater of 2.64.3 or older waits only
30 seconds and doesn't know `starting`, and it is already installed, so the new host makes up for it (`api::Startup`):

- For its first 15 seconds up `/health` answers `503 {"starting": true, "process": …}`. An upgrade that
  fails ends the host, and the updater restores the old one.
- After that it answers a success with its version, fingerprint and computer, `starting` beside them, so the
  updater is content.
- To the desktop app (`/health?app=true`) it stays `503` until the API is ready. Whatever else asks `/health`
  (`codync-host status`, the desktop's SSH connection, `npm run dev`) takes the host for running from then on, and its
  other requests wait for the API.

**Known limit**: with an updater of 2.64.3 or older, an upgrade that fails after those 15 seconds isn't rolled back. The
service starts the new host again, which goes on from the last whole step; 2.64.3 still runs on that data. A newer
updater still puts the old host back, since it waits until the new one no longer says `starting`.

Nothing before `take_over` may read the whole database: `Store::open` creates no index an older one lacks
(`schema::index_chats` does), or the answer comes only after it.

A host stopped on the way loses nothing: the steps after 21 are one transaction, those before can run again, and
2.64.3 reads what either leaves.
A step that looks through `entries` skips the kinds `tool` and `thought` (`schema::SAID`), most of a large database.
`database_upgraded` reports how long it took ([events](../../reference/analytics-events.md)).

The host bundled in the Mac desktop app is updated with the app. Homebrew hosts use
`brew upgrade leepokai/codync/codync-host`, followed by `codync-host install`.
Development builds must be rebuilt. The independent updater refuses to overwrite
those installations. The Linux desktop app uses the installed host, which updates
with the commands above, independently of the app.
