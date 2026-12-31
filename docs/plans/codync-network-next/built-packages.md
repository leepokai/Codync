---
description: Read when you ask why the network screens, the access rules, a moved computer's address, cloud assistants across the network or the local MCP server were built as they are.
---
# codync-network: the built packages

Packages 1, 2, 4, 5 and 6 of [what's left](../codync-network-next.md), as they were planned on 2026-10-26, each with what was chosen when it was built. How they work now: [codync-network](../../features/codync-network.md), [cloud assistants](../../features/cloud-assistants.md).

## Contents

- [1. Network screens in the apps (built, 2.29.0)](#1-network-screens-in-the-apps-built-2290)
- [2. Access rules (ACL) (built)](#2-access-rules-acl-built)
- [4. A computer's address after it moves (built)](#4-a-computers-address-after-it-moves-built)
- [5. Cloud assistants beyond the connected computer (built)](#5-cloud-assistants-beyond-the-connected-computer-built)
- [6. A local MCP server for agents that aren't Codync bots (built)](#6-a-local-mcp-server-for-agents-that-arent-codync-bots-built)

## 1. Network screens in the apps (built, 2.29.0)

Built as below, with these choices: no QR on the invite (nothing scans one: joining happens on a computer, by
paste); other computers' bots stay out of the bot list (the recommended default); the desktop's remove dialog offers
"Remove" and "Remove with its invites" instead of a toggle. What it does now: [feature](../../features/codync-network.md#set-it-up).

**Goal**: everything `codync-host network` does, done from the desktop app and the terminal; phones see the
network without changing it.

### Host

- `networkStatus` and `networkPeers` already return what the screens need: this computer's name and role, the
  connector, and the other computers with role, online, and the bots they offer (`host/src/api/network.rs`).
  Check each field against the UI below and add what's missing. Keep the JSON additive.
- **Live updates**: emit a `network` event (`hub.events`, like `cloud`) when membership, roles, names or presence
  change, so clients refresh without polling. The node learns of changes on hellos and merges
  (`host/crates/network/src/node/`). Add a change hook to `Node` (a `watch` channel, or a callback set by the host).
  That's a crate API addition.
- **Read-only for phones**: a new method `networkView` (status plus peers, no invite and no recovery). Leave it off
  `LOCAL_ONLY` so paired devices can call it over the encrypted channel. Don't open the existing methods: `networkInvite`
  must stay local.
- The recovery code exists only in `networkCreate`'s answer. The UI must show it once, make the user confirm they
  saved it, and never fetch it again: the host doesn't keep it.

### Desktop (`apps/desktop/src/renderer/views/settings/ComputersView.tsx`, store in `store/`)

A "Network" section on the computer's settings page, styled like the cloud and approval rows already there:

- **Not in a network**: two actions, Create (a computer name defaulting to the host name, plus the connector:
  public, private or a relay URL) and Join (paste an invite, name).
- **Create** shows the recovery code once in a dialog: copy button, a "I saved it" confirmation, and the warning
  that it moves ownership if this computer is lost.
- **Invite**: a one-time code with a QR and its one-hour expiry, copyable.
- **Computers**: one row per computer with name, role badge, online dot and how many bots it offers. Actions by
  role: the owner can promote (admin) and remove; an admin can remove members. Remove confirms in a dialog, with the
  cascade option explained ("also removes the computers it invited; for a stolen computer").
- **Recover**: enter a recovery code to become the owner.
- Calls go through `window.codync`, using the host's loopback API like `setApproval` does
  (`store/cloud.ts`, `ComputersView.tsx`). There are no static inline styles ([desktop styles](../../guides/desktop-styles.md)).

### Terminal (`host/src/tui/`, overlays in `view/`, keys in `app/overlay_keys.rs`)

The same as the desktop, as an overlay reached from the computer view, keyboard-driven, with confirmations as in
`view/computer_access.rs`. The terminal runs on the computer, so it gets the full set.

### iPhone and Android (read-only)

- In each computer's settings (iPhone `apps/ios/Views/SettingsView.swift` and the computer rows; Android
  `SettingsView.kt`): a "Network" row. It opens a list of the computers in the network, with name, role, online
  and offered bots, plus a note that changes are made on a computer. It's hidden when the host is too old
  (`networkView` unknown) or the computer isn't in a network.
- iOS menus and sheets stay native (`.codyncSheet`, `DropdownMenu`). Android uses the `design` module only.

### The bot list (decide with the user before building)

Recommended default: **don't** mix other computers' bots into the bot list. A phone chats with a computer's own
bots, and a remote bot is reached by asking a local one. Show them in the network screen under their computer
instead. If the user wants them in the list, that is a separate change.

### Cloud assistants switch

Next to "Reach from anywhere" in the desktop and terminal: "Cloud assistants" (`setAssistants`). It carries the
same warning as the manual: the relay can read these calls. Phones show it read-only (it's in `cloudStatus` as
`assistants`; phones need it through `networkView`, or a field next to it). The manual's Cloud assistants page then
describes the switch, not only the command.

### Done when

The desktop app and the terminal can create, invite, join, list, promote, remove and recover on two real hosts.
Phones list the computers. The live event updates every client. Analytics: `setting_changed` for the assistants
switch is already there, and `network_joined` exists; add events for the screens the way
`docs/features/analytics.md` describes.

## 2. Access rules (ACL) (built)

Built as the recommended model below. What it does now: [feature](../../features/codync-network.md#who-reaches-this-computers-bots).

**Goal**: choose which bots each computer offers, and which agents may message them, before a network is ever
shared with other people.

### Model (recommended)

Enforced by the **receiving** computer, like the message budgets: no rule depends on the sender's goodwill, and
nothing new crosses the wire beyond a refusal reason.

1. **Offered to the network**, per bot: a switch, on by default so nothing changes for current users. A bot that's
   off isn't published to the network (`network::publish` filters it), so other computers don't list it, and
   letters to it are refused like letters to an unknown agent. Store it on the bot (`BotConfig`, additive field),
   editable wherever bot settings are: it narrows or widens exposure within the user's own network.
2. **Inbound rules**, per computer: an ordered list of `{from_computer, from_agent, to_bot, allow|deny}` with `*`
   wildcards. The first match wins, and with no rules everything is allowed (today's behavior). Put the check in the
   crate (`Node::set_rules`, checked in `node/inbound.rs` `take()` before handing over), so the standalone daemon
   gets it too (a `rules.json` beside `agents.json`, plus CLI commands). The host stores its rules in kv and pushes
   them to the node. Refuse with a clear reason, for example "laptop doesn't take messages from server's agents".
   The sender's `message_bot` returns it as the tool error. Replies (`reply_to` an outstanding request) always pass,
   or a rule added mid-request would strand it.
3. **Cloud assistant scope**: per bot, "Reachable by cloud assistants", on by default, checked in
   `chat/team/assistant.rs` for `list_bots` and `message_bot`.

The master switches stay loopback-only: being in a network and assistants on or off. The per-bot switches and the
rules are bot or computer settings. Editing rules is local-only (desktop and terminal), like membership. Per-bot
switches may be changed from any paired device.

### Clients

The per-bot switches go in bot settings on every client (iPhone `BotDetailsView`/`BotEditorView`, Android
`BotDetailsView.kt`/`BotSettingsForm.kt`, desktop bot details, terminal bot settings). The rules editor goes in the
desktop and terminal network screen; phones show the rules read-only.

### Tests

Crate: rules match, first match wins, wildcards, replies pass, the daemon's rules file. Host: an unoffered bot isn't
published and its letters are refused, and the assistant scope applies. e2e: two hosts, a deny rule, and a refused
`message_bot` that shows the reason in the sender's chat.

## 4. A computer's address after it moves (built)

Built as below: `follow_addr` in `node/mod.rs` watches `Endpoint::watch_addr`, waits 2 s for a burst to settle,
re-signs `Locate` when the address differs from the roster's and hellos everyone; the unit test moves a computer with
a watched address and checks the other computer's roster.

Before: a computer signs where it is into the roster only when the host starts (`refresh_my_addr`). With the `private`
connector and no Tailscale, a laptop that changes networks can't be found until its host restarts. Watch the
endpoint's addresses (iroh exposes changes), re-sign `Locate` when they change, and hello everyone. The roster keeps
only each computer's newest location, so this doesn't grow the log. Test: change addresses in a two-node test.

## 5. Cloud assistants beyond the connected computer (built)

Built with the second option: the host sends letters for the assistant as `cloud-assistant` (reserved: no bot gets
that address name), which it may send as without offering it (`Node::set_senders`); answers come back into the
assistant's replies (`remote::Asker::Assistant`). The Cloudflare Worker's tool descriptions mention `name@computer` ids.

Before:

The connector reaches only the bots of the computer it talks to. To reach that computer's network: publish the
assistant as an agent of that computer (or let the host send letters for it under a reserved name), route
`message_bot` to `name@computer` through `chat::team::remote`, and keep replies in the assistant's reply store. Mind
the ACL from package 2: the assistant is a sender like any other.

## 6. A local MCP server for agents that aren't Codync bots (built)

Built as `codync-host mcp network`: the cloud assistant's tools, backed by the host (`agentCall`), plus a Network
address and a mailbox per agent session (`whoami`, `set_name`, `check_inbox`), each session its own replies; bots'
answers and letters both wait for `check_inbox`, instead of knocking into the session.
[Feature](../../features/codync-network.md#coding-agents-sessions). Next phases: [agent sessions](../../archive/agent-sessions.md).

Before:

Claude Code or Codex sessions on the same computer use the standalone daemon's CLI today. Give them an MCP server:
`codync-host mcp network` over stdio, or the daemon's own. It offers `list_bots`, `message_bot` and `read_replies`,
backed by the host, with the session registered as an agent. It's a local alternative to the cloud connector and
needs no cloud.
