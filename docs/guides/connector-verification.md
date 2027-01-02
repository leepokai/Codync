---
description: Read before you check that the listed connectors still work, or when you ask what the last check covered.
---

# Connector live verification

Run from the repository root on macOS:

```sh
cd host && cargo build && cd ..
python3 tools/check-connectors.py --network --slow
```

The script starts the built host on an ephemeral loopback port with a temporary
`CODYNC_HOME` and cloud access disabled. It uses a separate real Keychain key,
stops its host and MCP proxies, deletes that key, and removes its data directory.
It does not change existing bots, connectors or third-party accounts. npm may
retain downloaded packages in its normal cache. Requires Python 3, Node/npm,
an unlocked macOS Keychain, and network access for `--network`.

Without flags the deterministic checks still use real host processes, HTTP,
SQLite, Keychain and MCP subprocesses. `--network` additionally exercises live
providers. `--slow` waits for the production 90-second handshake timeout.
Failures produce a nonzero exit code; live provider failures are not skipped.

## Contents

- [Editing a custom remote connector](#editing-a-custom-remote-connector)
- [Recorded result: 2026-10-05, macOS](#recorded-result-2026-10-05-macos)
- [Coverage](#coverage)
- [Limits and known gaps](#limits-and-known-gaps)

## Editing a custom remote connector

`updateConnector` also accepts `name`, `description`, `url` and `headers` for a
custom URL connector. Omitted fields stay unchanged. At the same URL, headers
merge case-insensitively and `null` removes a header; OAuth sign-in is retained.
OAuth manages the Authorization header while a sign-in configuration exists.

Changing the URL requires an explicit `headers` object, which replaces all old
headers (`{}` clears them). The host clears OAuth registration and tokens,
invalidates pending sign-ins and refreshes, and checks the new endpoint's sign-in
requirements using only the newly supplied headers. Even changing away and back
requires fresh sign-in. When the endpoint revision changes, an existing proxy on
streamable HTTP sends its next request to the edited endpoint without the old HTTP
session (a new server that needs a session refuses it, and the proxy answers that the
tools reconnect from the next turn rather than trying the older transport), and one on
the older SSE transport refuses further requests, so an old SSE posting URL or HTTP
session never receives the replacement credentials. A fresh tool process uses the
edited endpoint: every bot with the connector on starts its agent again for its next
turn, and one that can't reopen its session is told the conversation so far. HTTPS is
required except for parsed loopback HTTP hosts; URLs with user information or fragments
and invalid headers are refused.

Discovery never overwrites a concurrent edit or credential refresh: the caller
must reread and retry. Verification checks the saved definition before and after
the handshake; another edit cannot supply its readiness result. Token refreshes
may advance the same grant, but sign-out or a new registration invalidates the check.
URL or header changes advance the revision, including when values are later restored. Remote URL or header changes are saved before
verification so OAuth can use the new endpoint. A failed check leaves them saved.
Existing proxies are already invalidated, so bots using the connector refresh their
tools whenever the revision moved, even when the check failed; their new proxies
reach the saved endpoint once sign-in or corrections let it answer. Local runtime edits instead check before saving.
Changing only a name or description performs no check and returns `verify: null`.
Explicit `url` or `headers` requests verification even when unchanged. After
sign-in, repeat `updateConnector` with the current URL to verify and refresh bots
without resending credential values. Registry
connectors are still managed through reinstall, pending the registry-input work.

## Recorded result: 2026-10-05, macOS

`python3 tools/check-connectors.py --network --slow`: **15/15 passed**.
The timeout check returned after 90.0 seconds and confirmed the child had exited.
The script successfully removed its temporary host data and Keychain entry.

Also passed `cargo build`, the 26 non-ignored `market::` unit tests, and
`cargo test --bin codync-host platform_keyring_roundtrip -- --ignored --nocapture`.
The latter explicitly runs the OS-keychain test skipped by the normal suite.
Python syntax compilation and whitespace checks passed. This is evidence for
the current local worktree, which includes unrelated uncommitted changes; it is
not a released-build certification.

## Coverage

- Reject incorrect local credentials, then correct them through
  `credentialUpdateConnector` without reinstalling.
- Inject encrypted credentials through the actual `mcp local` proxy and discover
  tools in a real subprocess. Public listings omit credentials and command args.
- Check the connector record is encrypted in SQLite; restart the host and verify
  it can recover credentials through the OS Keychain.
- Edit a custom local connector through `updateConnector` (what an edit does:
  [connector credentials](../features/connector-credentials.md)): new `args` keep
  the id, verify as ready and `connectorRuntime` returns the new command line; an edit
  that won't start leaves what's saved as it was. Bot assignments and the bots' tool
  refresh are not covered here (`host/src/market/connector_update.rs` tests them).
- Import a pasted `mcpServers` configuration and verify the resulting connector.
- Reject a missing runtime and a malformed MCP initialize response.
- Verify authenticated remote MCP using JSON and streamable HTTP SSE responses,
  session ID propagation, tool discovery, a harmless echo tool, and deletion.
- Exercise a local OAuth authorization server: resource/server discovery, dynamic
  registration, PKCE verification, forged state rejection, callback replay
  rejection, 401-driven token refresh, refresh rejection, token redaction, and
  cancellation. No actual third-party account login is involved.
- With `--slow`, leave a connector unresponsive for 90 seconds and verify the
  timeout error and that its process has been reaped.
- With `--network`, install official
  `@modelcontextprotocol/server-filesystem@2026.8.31`, discover its tools, read
  a generated test file, and verify it refuses access outside the allowed folder.
- With `--network`, install the DeepWiki HTTPS endpoint, discover tools, and call
  `read_wiki_structure` for the public `modelcontextprotocol/python-sdk` repository.
- With `--network`, resolve Context7 through the live MCP Registry, install its
  registry-selected pinned npm package, and verify MCP initialization/tool listing.

Not covered by the script yet: a key-header remote connector whose server answers 401 showing
`needsReconnect`, and `connectorDetails` (the installed connector page). Unit tests cover them:
`host/src/mcp/remote_health_tests.rs` (the bridge reports a refused key once and a working one clears it),
`host/src/api/connector_credentials_tests.rs` (Reconnect shows until a new key is saved),
`host/src/market/details.rs` (a page never carries a saved value) and `host/src/market/health.rs`
([connection health](../features/connector-credentials.md#connection-health)).

## Limits and known gaps

This checks the shared host API and MCP execution paths. It does not drive the
iOS, Electron or terminal installation UI, log into real provider accounts,
exercise the phone's OAuth deep link, Composio, 1Password, Linux Secret Service,
or the older separate GET-stream/POST-message SSE transport.

Source inspection on 2026-10-05 found this outstanding workflow issue (the install
forms' retry, which kept the connector saved with the first values, was fixed in 2.25.0:
the host now rebuilds an installed registry connector when new values come in):

- Adding a custom connector, or importing a config, finishes without running
  `connectorVerify` in every client. The host checks one itself only when it is Composio,
  added by its URL, and [a request waits for it](../features/marketplace/request-cards.md#completed-without-its-card).
  An install from the registry is checked, or opens the connector's sign-in page, in
  every client (in the terminal UI since 2.68.0). The host enables newly installed
  connectors before readiness is verified. Saving successfully is therefore not
  evidence that a connector can run.

These checks add verification tooling only; they do not change shipped behavior.
