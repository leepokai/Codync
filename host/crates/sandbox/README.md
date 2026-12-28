# codync-sandbox

Run a process tree under an OS sandbox, set up in milliseconds whatever the size of the folders:
everything readable but the hidden paths, nothing writable but the listed roots, and a lock list that stays
read-only inside those roots, even for paths that don't exist yet (git hooks, an agent's settings).

| OS | Backend | Support |
| --- | --- | --- |
| macOS | Seatbelt (`sandbox-exec`), deny-default base rules from [Codex](vendor/codex/UPSTREAM.md) | Full |
| Linux with bubblewrap (`bwrap` in a system folder, unprivileged user namespaces allowed) | bubblewrap, ported from Codex, + its seccomp filter (no socket but a Unix one with the network off, no VM socket with it on) | Partial: locked paths that don't exist yet are restored after the work, not refused; before Linux 6.12, abstract Unix sockets made outside the tree stay reachable with the network on (6.12+ scopes them out with Landlock) |
| Other Linux 5.13+ | Landlock | Partial: locked paths inside writable roots are restored after the work, not blocked; older kernels lack more, and `probe()` says why bubblewrap isn't used (`sudo apt install bubblewrap`, or AppArmor) |
| Windows 11 24H2/25H2 with the August 2026 update or later | Microsoft's MXC process container (`mxc-sdk`), modeled on Codex; started through `exec` in a helper process | Partial: locked paths whose folder is renamed away or doesn't exist yet are restored after the work, not refused; links can't be made; without a signed-in desktop, PowerShell and x64 programs on ARM64 can't start |
| Older Windows, others | none | Unsupported |

`Network::Ports` holds a tree to a few `localhost` ports and no other address, TCP or UDP, for a program that puts a
proxy of its own there: on macOS and under bubblewrap. Landlock and Windows can't, and `ports_gap()` says why.

It knows nothing of agents or apps. Codync builds the policy (which folders a bot may write, each agent's state
folders, the lock and hide lists): see [Codync sandbox](https://github.com/leepokai/Codync/blob/main/docs/plans/codync-sandbox.md).

`cargo test -p codync-sandbox` runs the known escapes for real under this computer's backend (`tests/escapes.rs`;
`tests/escapes_windows.rs` on Windows, from the signed-in user's session).

## Status

0.x, developed inside [Codync](https://github.com/leepokai/Codync), whose host runs plan threads' agents in it, and
mirrored here read-only. The API changes with Codync. Report issues here; send pull requests to
[Codync's `dev` branch](https://github.com/leepokai/Codync) (`host/crates/sandbox`).

## License

Apache-2.0. `vendor/codex/` is OpenAI Codex's, Apache-2.0, with its `LICENSE` and `NOTICE`. On Windows it links
Microsoft's `mxc-sdk` (MIT).
