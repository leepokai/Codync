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
