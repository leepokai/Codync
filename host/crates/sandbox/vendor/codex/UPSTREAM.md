# Vendored from OpenAI Codex

- Source: https://github.com/openai/codex, `codex-rs/sandboxing/src/`
- Commit: `640a5d9e2442628656617620ff45059c2c2aacc2` (2026-12-12)
- License: Apache-2.0 (`LICENSE` and `NOTICE` here are Codex's, copied unchanged)

| File | Used for |
| --- | --- |
| `seatbelt_base_policy.sbpl` | The deny-default base every macOS profile starts from |
| `seatbelt_network_policy.sbpl` | Added when the policy allows the network |
| `seatbelt_preferences_policy.sbpl` | Added always: Codync reads are unrestricted, as in Codex's full-read mode |

The files are copied unchanged. Codync's own rules (writable roots, locked and hidden paths, the
`fcntl` and `TIOCSTI` denies Codex adds in code) are built in `src/macos.rs`, after these.

To update: copy the three files from a newer Codex commit, update the commit above, run
`cargo test -p codync-sandbox` on macOS (the escape tests run real `sandbox-exec`).

## Ported, not copied: the Linux bubblewrap backend

- Source: https://github.com/openai/codex, `codex-rs/linux-sandbox/src/bwrap.rs` and `src/seccomp.rs`
- Commit: `48056df0e4609ead93c7224c0a0d15f8aa107ecb` (2026-12-13)
- License: Apache-2.0, as above

`src/bwrap.rs` follows Codex's `bwrap` arguments (namespaces, `--new-session`, `--die-with-parent`, `--cap-drop ALL`,
`--ro-bind / /`, `--dev /dev`, writable roots bound, read-only subpaths bound again, hidden folders as a `000`/`111`
tmpfs, a hidden path behind a writable symlink refused) and `network_off` is Codex's `NetworkSeccompMode::Restricted`
filter. Rewritten for Codync's `Policy`, without Codex's synthetic mount targets for missing paths (the `Snapshot`
covers those), WSLg, proxy routing or its bundled `bwrap`. On a newer Codex, compare those two files and run the
escape tests in an Ubuntu 22.04 VM with bubblewrap installed.
