---
description: Read before you call the host from a program on its own computer, or change whom its local API answers.
---
# On one computer

What programs on the host's own computer (commands, bots' tool servers, the terminal UI, the desktop app, SSH tunnels) go by. Phones and other computers come in through the encrypted channel, which asks none of this ([connections and accounts](../connections.md)).

Several people may use one computer, each with a host of their own, so a host may hear from another user's program. When a call brings a token it knows, the host asks the system whose program holds the other end of the connection (`api::Peer`, once per connection). It answers its own user's programs and root's; any other hears `403`, "this host answers only the programs its own user runs…" (`local_token_rejected`, `reason` `user`).

## The question

It is about one connection (`local_peer::Link`, its two addresses).

| System | How it tells | Root's programs |
| --- | --- | --- |
| Linux | The user in the far end's line of `/proc/net/tcp` and `tcp6` | Told apart (`Holder::Root`) |
| macOS | As `lsof` does, among the sockets this user's programs have open. Only root is shown another user's, so an end none of them has is another user's | Another user's |
| Windows | `GetExtendedTcpTable` names the process, its token the user | Another user's |

It takes a few milliseconds. Then the host looks once more whether the connection is still open (`local_peer::made_by_ours`): a program that hangs up frees its address, and whoever is found there may be the next one.

Three answers are neither yes nor no:

- **Nobody.** The caller has hung up, or the system doesn't show its end yet: the host asks again for 250 ms, then refuses.
- **Root.** The host answers it: root can read every user's files anyway, and calls through Tailscale's SSH server or WSL 2's localhost relay come as root's.
- **Untold.** Where the system keeps the answer to itself (an app container, a sandbox that hides other programs, a kernel whose tables hold no line at all), the token alone decides. One program that can't be looked at, or a connection missing from tables that hold others, is no such case.

## What follows

- Run `codync-host` as the user whose host it is, without `sudo`. On macOS root's calls read as another user's, and so do those through an SSH server that root runs itself (Tailscale's). macOS's own and OpenSSH on Linux connect as the user who signed in.
- Over SSH, sign in as the host's user. Another account's calls are refused, with the right token too.

## The data folder

On macOS and Linux it is its user's alone (mode 0700). `service::make_data_dir` makes it so, and again at each start of the host, since it holds the chats and the token. So a program of another user, such as a web server with an account of its own, can't read a bot's folder in there either: what it serves belongs in a project folder. On Windows the data folder lies in the user's profile, which the system keeps to its user.

## Tests

- `host/tests/other_user_e2e.rs` walks it with a second account on Linux: it runs the caller as `nobody` through `sudo`, which asks for no password on CI's runners, and is skipped where it does.
- The unit tests in `local_peer.rs` stand in another user's id for the second account, on all three systems.

A second account on macOS or Windows is not walked.
