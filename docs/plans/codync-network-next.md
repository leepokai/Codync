---
description: "Read before you build what is left of the codync-network: our own relays, account networks, the roster cap or Windows."
status: building
updated: 2026-12-29
---
# codync-network and cloud assistants: what's left

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Rules for whoever builds this](#rules-for-whoever-builds-this)
- [3. Codync's own relays as the default connector](#3-codyncs-own-relays-as-the-default-connector)
- [7. Lifting the roster's per-computer cap](#7-lifting-the-rosters-per-computer-cap)
- [8. Account networks and several networks per computer](#8-account-networks-and-several-networks-per-computer)
- [9. Windows](#9-windows)
- [10. A connector users host themselves (decide first)](#10-a-connector-users-host-themselves-decide-first)
- [The built packages](#the-built-packages)

## Goal

The computers of one user reach each other with nothing to run and nothing to set up by hand, on every system Codync runs on, and the user says in the apps who may reach which bot. Reached when the open parts below are built or dropped. Each one ships on its own.

2.28.0 shipped the network (`host/crates/network`, crate `codync-network`) and the cloud assistant connector (`mcp.codync.dev`). How it works now: [codync-network](../features/codync-network.md), [cloud assistants](../features/cloud-assistants.md). Why: [design](../design/codync-network.md).

## Decided

- 2026-10-26: **Membership is decided at a computer**, in the desktop app or the terminal; phones get read-only views, and the cloud never admits. Why: it is the same rule as pairing a device.
- 2026-10-26: **The receiving computer enforces the access rules.** Why: no rule then depends on the sender's goodwill, and nothing new crosses the wire but a refusal's reason.
- 2026-10-26: **A bot is offered to the network by default**, with a switch per bot. Why: nothing changes for current users.
- 2026-10-26: **Replies to an outstanding request always pass the rules.** Why: a rule added mid-request would strand it.
- 2026-10-26: **No QR on the invite.** Why: nothing scans one; joining happens on a computer, by paste.
- 2026-10-26: **Other computers' bots stay out of the bot list** and show in the network screen under their computer. Why: a phone chats with a computer's own bots, and a remote bot is reached by asking a local one.
- 2026-10-26: **The remove dialog offers "Remove" and "Remove with its invites"** instead of a toggle. Why: not recorded.
- 2026-10-26: **The recovery code is shown once** and never fetched again. Why: the host doesn't keep it.
- 2026-10-26: **The host sends letters for a cloud assistant under the reserved name `cloud-assistant`**, instead of publishing it as an agent. Why: not recorded. Since #710 such a letter also names the assistant app.
- 2026-10-26: **Several networks run as one node each**, not one node with several rosters. Why: [design](../design/codync-network.md#several-networks-one-node-each).
- 2026-10-26: **Codync runs relays of its own for the default connector.** Why: users never run a relay, and the public ones are rate-limited and not for production.

## Parts

| Part | State | Pull request |
|---|---|---|
| 1. Network screens, cloud assistants switch | built | `f77bdfb1b3`, `eae6fcfa95` |
| 2. Access rules, per-bot switches | built | `63bcd807f4` |
| 3. Codync's own relays as the default connector | open | |
| 4. A computer's address after it moves | built | `d965ae1a14` |
| 5. Cloud assistants beyond the connected computer | built | `2946936c5a` |
| 6. A local MCP server for agents that aren't Codync bots | built | `d2b87f1913`, #594 |
| 7. Lifting the roster's per-computer cap | open | |
| 8. Several networks per computer | built | `f05d66d096` |
| 8. Account networks, a list of offered bots per network | open | |
| 9. Windows: the daemon's control door, knocking into Claude Code | open | |
| 11. Bounds on what other computers send | built | `18205f1ada`, `cc1e5a366e`, #594, #1779, #1782, #1783 |
| 11. Identity, reply matching and connector rules | open | |
| 12. Cloud assistants with an address and mailbox: [its own plan](cloud-assistant-addresses.md) | built | #708, #703, #710 |

## Open decisions

- 3: whether to rent the two servers for Codync's own relays now. No recommendation yet.
- 10: whether to offer [a connector users host themselves](#10-a-connector-users-host-themselves-decide-first). No recommendation yet; until then the full-cloud path is the one to document, if anyone asks.

## Not doing

- Changing membership from a phone or from the cloud: it is decided at a computer.
- Mixing other computers' bots into the bot list: a remote bot is reached by asking a local one.

## Rules for whoever builds this

- **Host owns the logic** ([overview](../architecture/overview.md#host-owns-the-logic)). Rules, checks and state live
  in the host or the crate, and clients only show them and send intents. A client that needs data gets a new host
  method.
- **Every client in the same change** (AGENTS.md, cross-platform UI): iPhone (`apps/ios/`), Android (`apps/android/`),
  desktop (`apps/desktop/`, one codebase for macOS, Linux and Windows) and the terminal UI (`host/src/tui/`). Name
  every client a package leaves out, and why, in the PR.
- **Membership is decided at a computer.** The `network*` host methods and `setAssistants` are loopback-only
  (`host/src/api/devices.rs`, `LOCAL_ONLY`), the same rule as pairing a device. The cloud never admits. Keep that:
  only the desktop app and the terminal (both on the computer) change membership. Phones get read-only views.
- **Compatibility**: new fields and methods are additive. An app that calls a method an older host lacks gets
  "unknown method", so it hides that section and doesn't show an error. No `minApp` change unless something is
  renamed or removed ([compatibility](../reference/compatibility.md)).
- **The crate**: a change to `host/crates/network` raises its 0.x version (minor for API additions) once per release.
  `network-crate.yml` checks that, then mirrors the crate to `leepokai/codync-network` and publishes it. Merge
  `dev → main` with a merge commit, never a squash: the mirror only fast-forwards
  ([crate releases](../guides/development/releases.md#crate-releases)).
- **Release**: a minor bump of the app version (feature). Write the iPhone and Android WhatsNew sections when a phone
  app changes.
- **Docs** in the same change: the feature doc, the design doc's "Next" list, the user manual (`teamwork.mdx`
  "Bots on your other computers", `cloud-assistants.mdx`), and privacy if what the cloud or relay sees changes.
- **Process**: one worktree per package (`feat/network-ui`, …), the `after-code-change` workflow, minimal e2e on the Mac
  (the desktop app through `npm run dev`, the iPhone simulator, the terminal in tmux), Android's
  [in the cloud](../guides/test-stack/in-the-cloud.md). Two hosts on one Mac work for the network ([the earlier e2e](../features/codync-network.md#code-and-verification)).
- Never name another product a feature copies, in code, docs or commits.

## 3. Codync's own relays as the default connector

Users never run a relay. Codync runs `iroh-relay` on two small VPSs (North America and Europe, ACME TLS), and the
default connector points at them instead of n0's public relays, which are rate-limited and not for production. Keep
`public` (n0) for development, and keep the URL and `private` connectors. Operations: hosting, DNS
(`relay-na.codync.dev`, …), monitoring, and keeping `iroh-relay` in step with the crate's iroh version. Code: the
default connector, the privacy policy's third-party list, and the design doc's relay table. Ask the maintainer before
renting servers.

## 7. Lifting the roster's per-computer cap

Each computer may have at most 256 roster entries, the oldest kept. An owner or admin that has made 256 admissions,
promotions and removals can make no more (documented in the feature doc's "Not yet"). Fix: hellos that carry the
changes since the last exchange (a version vector or a hash per signer) instead of the whole log. Then compaction
can drop entries that no longer count (an admission whose computer was removed, for example) without the 1 MiB
frame as the reason. This is a wire change: keep old peers working by falling back to the whole log.

## 8. Account networks and several networks per computer

Several networks per computer is built (2.29.0), with one node per network instead of one node with several
rosters: [design](../design/codync-network.md#several-networks-one-node-each). Account networks and per-network
lists of offered bots are still to do.

- **Account networks**: the account vouches for its computers, so a computer signed into the account is admitted
  without an invite. It's still signed by a member computer, never by the cloud.
- **Several networks per computer**: addresses get a network suffix (`reviewer@desk.home`), bare names resolve
  within the default network, and names that collide across networks stay apart. The crate takes several rosters,
  and the host stores one per network.

## 9. Windows

The standalone daemon's control socket and the Claude Code inbox are Unix sockets today. On Windows, add a named
pipe for the control door, and Claude Code's named pipe with its token (`reach.rs`, `bin/codync-network/control.rs`).
Then run the crate's tests on Windows in its mirror CI (`host/crates/network/.github/workflows/ci.yml` skips them).

## 10. A connector users host themselves (decide first)

Today the only self-hosted path is running the whole `cloud/` Cloudflare Worker with one's own Clerk and pointing the host at
it with `CODYNC_CLOUD_URL`. A lighter path, the host serving MCP itself behind the user's own HTTPS, needs its own
OAuth server, because ChatGPT and Claude require OAuth for remote connectors. The maintainer is still deciding whether to
offer this. Until then, document the full-cloud path in `cloud/README.md` if anyone asks.

## The built packages

What packages 1, 2, 4, 5 and 6 asked for, and what was chosen: [built packages](codync-network-next/built-packages.md).

2.29.0 bounds roster entries, letters' ids and addresses, and what another computer offers. Left for later, each
needing a design decision first:

- Rules naming a computer by its key, not its name. (Built: a removed computer's name is never given out again, #1659,
  and a rule that names nobody [says so](../features/codync-network/rules-that-name-nobody.md).)
- Letters knocked into Claude Code and Codex sessions: the daemon offering those sessions only to computers an
  allow rule names. (Built: each letter's body inside a random boundary, a `<codync_network_message>` closed only by
  its delivery's nonce, and the reply command's sender-chosen values shell-quoted, `reach::as_text`.)
- A reply matched to its waiting request only from the computer the request went to (`chat/team/remote.rs`).
- Custom connectors https only.

Built since: with the user's own relay set, no other is used (#1779, `node/relay.rs`); (#1783) the daemon's control
socket in a private folder, and the recovery code [asked for or piped in](../features/codync-network/command-line.md);
and (#1782) a letter budget per computer over all its agents, `asked` entries that expire, and a smaller first frame for
computers that aren't members.
