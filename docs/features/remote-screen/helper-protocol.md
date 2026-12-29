---
description: Read before you add or change a message between the host and Codync Screen or codync-screen on screen.sock.
---

# The screen helpers' protocol

The host and its screen helpers (Codync Screen on macOS, `codync-screen` on Linux) speak newline-delimited JSON-RPC 2.0 on `~/.codync/screen.sock`: requests from the host, notifications from the helper. Every message is a Rust type in `host/crates/screen-protocol` (`codync-screen-protocol`, never published). The viewers' own input doesn't go through it: it reaches the helper over WebRTC data channels.

- **Requests** (`src/request.rs`): a struct with its method and its reply's type (`Call`), so the host can only ask for what exists and gets a typed answer. `Request` and `Notification` are what the other side reads. ICE candidates and their bounds are there once, for both directions and both programs.
- **`fixtures.json`** has a message of every kind. A test reads each through the types and writes it back unchanged, and fails for a method without one.
- **`schema.json`** is written from the types and refuses unknown fields. A test fails when it is old; only the Swift tests read it.
- **At run time both sides ignore fields they don't know**, so an installed helper with one more field keeps working. The strictness is in the tests.

## Contents

- [Changing a message](#changing-a-message)

## Changing a message

1. Change the type, its fixture and the schema: `UPDATE_SCHEMA=1 cargo test -p codync-screen-protocol`.
2. Codync Screen can't link the crate and reads `[String: Any]`: change it by hand. `apps/screen-macos-tests/Tests/ProtocolTests.swift` checks the candidates and refusals it sends against the schema and reads the host's requests from the fixtures.
3. Its `status`, `session` and `stats` are built beside WebRTC and AppKit, outside that test package, so their fixtures are copies of what it sends: walk the real app when one of them changes.
4. Raise `PROTOCOL` only when the other side couldn't read the new form. Codync Screen names none and so speaks 1; the host gives a helper of another protocol no grants or displays, says so in `host.log` and reports [`helperOutdated`](../computer-use/capabilities.md#the-reasons).

`screen-linux.yml` runs for a change to the crate on every pull request, `screen-macos.yml` on release pull requests ([why](../../guides/test-stack/ci-jobs.md#macos-only-on-release-pull-requests)).
