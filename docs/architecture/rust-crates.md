---
description: Read when placing a Rust feature or separating a module from the host into a workspace library.
---

# Rust crate boundaries

Prefer an independent crate under `host/crates/` whenever a feature or module has a coherent responsibility that can be tested on its own. Apply this to new work and to the part of an existing feature you are changing.

1. Name the decisions the crate can make from ordinary inputs. Keep its public API small. Export values, errors and operations that callers need. Keep implementation details private.
2. Point dependencies one way. The host depends on the library. Pass facts, callbacks or a narrow executor into the library instead of importing the host, a database or an agent session. When two features share a real domain concept, give it one owner both can depend on.
3. Test the crate directly with `cargo test -p <package>` from `host/`. Exercise success, waiting, resumption and failure where applicable. Check the dependency tree and retain host tests for persistence, permissions and effects. Preserve existing serialized fixtures.
4. Keep a small helper in its existing module when a new package would only forward calls or create a cycle. A workspace boundary does not require a registry release.

For example, `codync-workflow` decides which steps can run given a graph and recorded attempts. Its script runtime accepts replies and returns requests. Only the isolated child runs it on real workflow input. `codync-schedule` supplies trigger values and calendar calculations. The host decides when to wake, authorizes actions, runs agents, saves attempts and delivers results.
