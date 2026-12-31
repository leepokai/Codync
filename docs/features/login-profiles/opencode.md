---
description: Read before you change how Codync signs an OpenCode login profile in or tells that it is signed in, or when that sign-in, or the user's own OpenCode, fails on a port in use.
---
# OpenCode accounts

Part of [login profiles](../login-profiles.md#an-account-is-one-folder). OpenCode 2 runs `auth login`, `auth list` and
its own terminal UI through one background service per computer, on one port
([what it does](../../upstream-agents/opencode.md)). Started in an account's folder (its slot), that service keeps the
port: no other login can sign in, and the user's own OpenCode can't start. So Codync starts none there:

- **Signed in or not** is read from the slot's files, never asked of the CLI (`opencode::signed_in` in the
  `codync-agent` crate): OpenCode 1's `auth.json` holds a login, or a database of OpenCode 2 holds a model provider's,
  the account's own (`data/opencode/opencode.db`) or that of the registry build standing in for a 1.x
  (`data/opencode/registry/opencode.db`). One is enough, and an MCP server's doesn't count. A file that can't be read
  leaves the last answer as it was.
- **Signing in** runs `opencode auth login --standalone`, a server for that command alone. Codync first looks for the
  flag in the installed OpenCode's `auth login --help` (`own_server_flag`): 2.x has it, and 1.x has neither the flag nor
  the service.
- **A service left in a slot**, by Codync before 2.67.1 or by a sign-in without the flag, ends as the host starts
  (`login_profiles::end_left_services`): the host deletes its registration, `state/opencode/service.json`, and the
  service, which looks for it every 5 seconds, leaves.

The default login has no slot: it is checked by starting `opencode acp` (`host/src/agent/auth.rs`) and signs in with
plain `opencode auth login`.

## Limits

- **A key in OpenCode's own config is no sign-in.** Every login reads `~/.config/opencode`, so a provider set up there
  answers on an account nobody signed in to. The account still reads as signed out: its bot's chat asks for a sign-in
  before the first message, and the pickers leave it out unless it is in use (seen on 2.7.0).
- **The help has 15 seconds to answer.** On a computer too busy for that, the sign-in runs without the flag, through the
  background service: it fails while another OpenCode's holds the port, and otherwise leaves one in the slot that holds
  it until the host starts again. The answer isn't kept, so the next sign-in looks again.
- **Not run on Windows**, where the service's port is 28894 (OpenCode 2.2.0 and later) instead of 49374.
- **No real account yet.** On the real OpenCode (2.7.0 and 1.19.6, Linux, 2026-12-30) three accounts signed in, each
  with a made-up API key. A sign-in that ends in a browser hasn't been run.

## Tests

Both on a stand-in for the CLI, `host/tests/fixtures/sign_in_opencode.py`, on macOS and Linux:

- `host/tests/opencode_sign_in_e2e.rs`: three accounts sign in while the user's own OpenCode holds the port, a check
  leaves the port free, an account holding 20 logins is signed in, and a service left in a slot ends with the next start.
- `apps/desktop/e2e/opencode-logins.spec.ts`: three accounts are added and signed in from Marketplace, then a bot moves
  to the third from its model panel, with the other two as its fallbacks.

A sign-in's end is counted by `agent_setup_finished`, with `loginProfile` for an account's
([events](../../reference/analytics-events.md)).
