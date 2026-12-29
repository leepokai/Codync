---
description: Read before you change how `network recover` takes the recovery code, or the standalone codync-network daemon's control socket.
---

# The recovery code and the control socket on the command line

Two programs have a `recover` command: `codync-host network recover` (`host/src/network_cli.rs`), which talks to the
host, and `codync-network recover` (`host/crates/network/src/bin/codync-network/main.rs`), which talks to the
crate's own [standalone daemon](../codync-network.md#bots-across-computers). Only the second one uses the control
socket below.

## Giving the recovery code

Both ask `Recovery code: ` on a terminal and read one line when something is piped in. A code given as an argument
is still taken, but asked for it stays out of the shell's history and the list of programs.

| | `codync-host network recover` | `codync-network recover` |
|---|---|---|
| Typed code | not shown (`ask::read_secret`) | shown as it is typed: hiding it needs a terminal library the crate doesn't have |
| Esc | cancels | nothing special; Ctrl-C stops it |
| Empty line | refused by the host: a code is 64 hex characters | `no recovery code given` |

- The standalone command asks before it connects, so with no daemon running it says so only after the code is typed.
- In the terminal the daemon itself runs in, nothing is asked: type `recover <code>` on one line. On Windows that is
  the only way, since the daemon has no control socket there. The program's help doesn't mention it.

## The daemon's control socket

macOS and Linux only (`bin/codync-network/control.rs`). Commands from other terminals reach the daemon over
`control.sock`, mode 0600:

1. in the state folder (`--dir`, by default `~/.codync-network`), when the socket's path is at most 100 bytes;
2. otherwise in a folder of its own in the temporary folder, `codync-network-<hash of the state folder's path>`;
3. or in that folder under `/tmp`, when the temporary folder's path is too long as well.

The folder of 2 and 3 is made with mode 0700. One that is there already must be a real folder (no link), belong to the
user the daemon runs as and be closed to everyone else; otherwise the daemon doesn't start and names the folder.

Each end checks which user the other runs as. The daemon answers its own user and root. A command takes an answer from
its own user, the state folder's owner (root asking a user's daemon) and root.

With 2 and 3 a command finds the daemon only with the same `--dir`, written the same way, and with 2 the same `TMPDIR`:
both work the path out for themselves. Otherwise it says the daemon isn't running.

Tests: the unit tests in `control.rs`, and
`the_daemons_socket_is_its_users_and_a_recovery_code_is_asked_for` in `host/crates/network/tests/two_computers.rs`, which
runs the built program. A connection from a second user account is covered by a unit test with another user's id, not
walked with a real second account.
