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
`fcntl`, `TIOCSTI` and XPC-service denies Codex adds in code) are built in `src/macos.rs`, after these.

To update: copy the three files from a newer Codex commit, update the commit above, run
`cargo test -p codync-sandbox` on macOS (the escape tests run real `sandbox-exec`).

## Ported, not copied: the Linux bubblewrap backend

- Source: https://github.com/openai/codex, `codex-rs/linux-sandbox/src/bwrap.rs` and `src/seccomp.rs`
- Commit: `48056df0e4609ead93c7224c0a0d15f8aa107ecb` (2026-12-13)
- License: Apache-2.0, as above

`src/bwrap.rs` follows Codex's `bwrap` arguments (namespaces, `--new-session`, `--die-with-parent`, `--cap-drop ALL`,
`--ro-bind / /`, `--dev /dev`, writable roots bound, read-only subpaths bound again, hidden folders as a `000`/`111`
tmpfs, a hidden path behind a writable symlink refused); `src/seccomp.rs` holds Codex's `NetworkSeccompMode::Restricted`
filter (network off) and `VmSocketRestricted` (network on), installed under Landlock too, and `/run/WSL` and
`/mnt/wslg/distro` are hidden as Codex's WSL masks do. Rewritten for Codync's `Policy`, without Codex's synthetic mount targets for missing paths (the `Snapshot`
covers those), WSLg, proxy routing or its bundled `bwrap`. On a newer Codex, compare those two files and run the
escape tests in an Ubuntu 22.04 VM with bubblewrap installed.

## Ported, not copied: the Windows MXC backend

- Source: https://github.com/openai/codex, `codex-rs/mxc-sandbox/src/` (`policy.rs`, `windows.rs`, `native.rs`,
  `availability.rs`, `README.md`)
- Commit: `6837a0f91427b6e31a8b360befacdab0552bbc36` (2026-12-13); Codex pins MXC at `c66201839d63`, Codync uses
  the published `mxc-sdk` 1.2.0
- License: Apache-2.0, as above

`src/windows.rs` follows Codex's request: a `ProcessContainer` with the `registryRead` capability, desktop UI
isolation and Win32k left on (PowerShell needs it), the SDK's probe (`base_container_api_present`,
`base_container_supports_deny_paths`), `spawn_with_extended_options` with inherited stdio, and the command line
quoted by MXC's `cmdline_from_argv_for_context`. `src/mxc_rules.rs` maps Codync's `Policy` (read-only volume roots,
locks as read-only or denied paths, hidden inside writable roots refused) and `src/restore_windows.rs` puts locked
paths back; neither has a Codex counterpart. Left out: Codex's managed-network proxy, deny globs, writable volume
roots, network shares and its environment transport (Codync's helper gets the policy on its command line). On a newer
Codex, compare `policy.rs`'s `build_request` and run `tests/escapes_windows.rs` in the Windows VM
(docs/guides/windows-testing.md).
