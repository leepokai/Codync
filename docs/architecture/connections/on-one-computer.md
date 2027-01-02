---
description: Read before you call the host from a program on its own computer, change whom its local API answers, or when something says another user has the port.
---
# On one computer

What programs on the host's own computer (commands, bots' tool servers, the terminal UI, the desktop app, SSH tunnels) go by. Phones and other computers come in through the encrypted channel, which asks none of this ([connections and accounts](../connections.md)).

Several people may use one computer, each with a host of their own, and a port belongs to whoever's program took it first: a command may find another user's host on its port, and a host may hear from another user's program. So each end of a local call asks the system whose program holds the other end.

## Who asks

| Who | When | Goes on with | Otherwise |
| --- | --- | --- | --- |
| The host (`api::Peer`) | Once per connection, when a call over it brings a token the host knows | A program of its own user, or the system's | `403`, "This host answers only the programs its own user runs…" (`local_token_rejected`, `reason` `user`) |
| The proxy that a bot with [a limited network](../../features/codync-sandbox.md#a-bots-network) goes out through (`sandbox::proxy`): what it passes on goes out as its user's | Once per connection, before it reads what the program wants | As the host | `403` (`sandbox_network_blocked`, `reason` `other_user`) |
| Commands, the status line, bots' tool servers, the terminal UI (`local_api::Key`) | For each new connection, before anything goes over it | A program of this user | "port 19222 is taken by another program (it belongs to another user)…" at once, also before a host of this user's ever ran here; the terminal UI says it in its own words and doesn't offer to install there (with a `--token`, only that it can't reach the address). The status line prints its own text as ever |

A new call that carries the token goes through `local_api::Key`; `repo-lint`'s `local-key` refuses any other way to send it; another service's key, or a command that shows the token, says so with `// local-key-ok: <reason>`. `localhost` in an address (`codync-host tui --url`) is tried as `127.0.0.1`, then `::1`. `codync-host analytics` saves the choice for its user's next start when another user has the port. `status`, `info` and `update` carry none: they read `/health` through `local_api::health`, which asks the same, so an `update` never takes another user's host for its own.

## The port

A host notes the port it starts on in its data folder (`port`, `service::note_port`). Its user's commands and Claude Code's status line go there unless `--port` says otherwise (`service::port`), so a host on a port of its own is found without naming it, and `install` run again leaves it there. `serve` doesn't read the note: without `--port` it takes the usual port.

## The question

It is about one connection (`local_peer::Link`, its two addresses), never about who listens on the port: a port changes hands between two looks, a connection that a program has taken doesn't.

| System | How it tells | The system's own programs |
| --- | --- | --- |
| Linux | The user in the far end's line of `/proc/net/tcp` and `tcp6` | Root's: told apart (`Holder::System`) |
| macOS | As `lsof` does, among the sockets this user's programs have open. Only root is shown another user's, so an end none of them has is another user's | Another user's |
| Windows | `GetExtendedTcpTable` names the process, its token the user | One that keeps its token from the host is told by the services' sign-in session (0) |

It takes a few milliseconds. Then the one that is called looks once more whether the connection is still open (`local_peer::made_by_ours`): a program that hangs up frees its address, and whoever is found there may be the next one. A caller needn't: what it sends goes over that very connection or nowhere.

Three answers are neither yes nor no:

- **Nobody yet.** A program takes a connection a moment after it was made, so a caller asks again for up to 20 seconds, the host for 250 ms.
- **The system's** (`Holder::System`). It may listen for anyone (a container's port, an SSH server), so a caller doesn't go on. The host answers it, since it may call for its user. On Linux, calls through Tailscale's SSH server or WSL 2's localhost relay come as root's, which can read every user's files anyway. On Windows, whoever signs in over SSH is in the services' session, and an administrator's programs there keep their token from those they run at the computer. A host lets them see it (`local_peer::show_user`), so one started over SSH is found there too.
- **Untold.** Where the system keeps the answer to itself (an app container, a sandbox that hides other programs, a kernel whose tables hold no line at all), the token alone decides, at both ends. One program that can't be looked at, or a connection missing from tables that hold others, is no such case.

## What follows

- Run `codync-host` as the user whose host it is, without `sudo`. On macOS root's calls read as another user's, and so do those through an SSH server that root runs itself (Tailscale's). macOS's own and OpenSSH on Linux connect as the user who signed in.
- Over SSH, sign in as the host's user. Another user's calls are refused, with the right token too, except where they read as the system's (above).
- Keep a call's connection open both ways until the answer is there. One whose sending half is closed before that (`shutdown(SHUT_WR)`) gets none: the HTTP server takes it for a caller that hung up.

## The data folder

On macOS and Linux it is its user's alone (mode 0700). `service::make_data_dir` makes it so, and again at each start of the host, since it holds the chats and the token. So a program of another user, such as a web server that runs as a user of its own, can't read a bot's folder or a thread's worktree in there either: what it serves belongs in a project folder outside it. On Windows the data folder lies in the user's profile, which the system keeps to its user.

## Tests

- `host/tests/other_user_e2e.rs` walks it with a second account on Linux and macOS, and a unit test of `sandbox::proxy` does for the proxy: they run the other program as `nobody` through `sudo`, which asks for no password on CI's runners, and are skipped where it does. CI runs them on macOS for a release only ([why](../../guides/test-stack/ci-jobs.md#macos-only-on-release-pull-requests)).
- The unit tests in `local_peer.rs` stand in another user's id for the second account, on all three systems.

No test walks Windows with a second account or over SSH: both were tried by hand, on Windows 11 and on Windows Server 2022 and 2025.
