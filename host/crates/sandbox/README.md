# codync-sandbox

Run a process tree under an OS sandbox, set up in milliseconds whatever the size of the folders:
everything readable but the hidden paths, nothing writable but the listed roots, and a lock list that stays
read-only inside those roots, even for paths that don't exist yet (git hooks, an agent's settings).

| OS | Backend | Support |
| --- | --- | --- |
| macOS | Seatbelt (`sandbox-exec`), deny-default base rules from [Codex](vendor/codex/UPSTREAM.md) | Full |
| Linux 5.13+ | Landlock | Partial: locked paths inside writable roots are restored after the work, not blocked; older kernels lack more (`probe()` says what) |
| Windows | none yet | Unsupported |

It knows nothing of agents or apps. Codync builds the policy (which folders a bot may write, each agent's state
folders, the lock and hide lists): see [Codync sandbox](../../../docs/plans/codync-sandbox.md).

`cargo test -p codync-sandbox` runs the known escapes for real under this computer's backend (`tests/escapes.rs`).

Apache-2.0. `vendor/codex/` is OpenAI Codex's, Apache-2.0, with its `LICENSE` and `NOTICE`.
