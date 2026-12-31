---
description: Read when you ask why cloud assistants have an address, a mailbox and rows in the access table, or before you remove the old names kept for older apps (read_replies, setAssistants).
status: building
updated: 2026-12-28
---
# Cloud assistants on the network

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Rollout](#rollout)
- [Analytics](#analytics)
- [Tests and end to end](#tests-and-end-to-end)
- [The rest of the design](#the-rest-of-the-design)

## Goal

ChatGPT, Claude on the web, Grok and any other hosted MCP client on `mcp.codync.dev` get an address and a mailbox on the network, as coding agents' sessions have, so a bot can answer one and write to it later. One table says who may do what on a computer, in place of four settings. Reached when that works in every client and the names kept only for older apps are gone.

How it works now: [cloud assistants](../features/cloud-assistants.md) and [access rules](../features/codync-network.md#access-rules). It built on the worker tools and per-app tokens of #649.

## Decided

- 2026-11-29: **One address per OAuth client of the account, never per conversation** (decision 5): all of the user's ChatGPT conversations are `chatgpt@cloud`, keyed by `(account, clientId)`. Why: Clerk's `clientId` for such a client is its metadata URL, the same for every user (checked with a real Claude sign-in); an id per install would only add an assistant to rename or forget.
- 2026-11-29: **The name comes from the client's domain**, never from what it calls itself. Why: any client could call itself "ChatGPT".
- 2026-11-29: **The account owns the address**, not a host. Why: each host's names hold different bots, so names given per host would differ between computers.
- 2026-11-29: **Cloud addresses are `x@cloud` and never carry a `.network`** (decision 2); a bare `@cloud` always means the cloud assistant. A computer may still be named `cloud`, and is then addressed `x@cloud.<network>`, which lists show in full. Why: not recorded.
- 2026-11-29: **Letters wait on the computer they were written on, on its disk** (decision 7), 30 days and 100 per computer; `check_inbox` asks every online computer. This reverses "replies in memory, kept off disk". Why: session mail and the bot's own chat are on that disk already, and replies then survive a restart and have no limit of 50.
- 2026-11-29: **A bot's reply is a letter in the asker's mailbox**, and `read_replies` stays as an alias until it is hardly used. Why: the old replies lived in host memory and were lost on a restart.
- 2026-11-29: **Bots and sessions here may always write to `x@cloud`** (decision 8): no setting, no rule, no UI, no migration. Why: the access table governs only what this computer can enforce as a receiver.
- 2026-11-29: **One access table per computer, keyed by sender**, in place of the Cloud assistants switch, the per-bot cloud flag and #649's levels. Why: who may do what was spread over four settings, with a fifth planned.
- 2026-11-29: **#649's `mcpMaxAccess` is dropped.** (decision 3) Why: the one table is the only place to look.
- 2026-11-29: **Defaults are `auto` wherever a sender can be held to it; no default and no migration is ever `allow` for anything that can be held to a ceiling.** (decision 1) This replaced the earlier "migrates to `allow`". An existing "Cloud assistants on" becomes `cloud:* → * auto`; sessions and new token apps default to `auto`; `full` becomes `allow` only for an app the user set to Full. Where `auto` can't hold: letters into a session's mailbox are delivered, and a bot whose agent can't be held to `auto` runs such requests as `ask`. Why: a new user's inbound rules should just work.
- 2026-11-29: **Cloud assistants may run routines and workflows only at `allow` with the matching scopes** (decision 4), off by default. Why: not recorded.
- 2026-11-29: **Phones may rename and forget assistants.** (decision 6) Why: a name isn't access, and the rules key on the client id.
- 2026-11-29: **The table is edited on the computer only** (desktop app and terminal UI); phones show it, and may flip a bot's Reachable by cloud assistants row alone. Why: as the network rules already were.

The numbers are the ones the pages below and the code name. What was built differently, and why, stands in the [rollout](#rollout).

## Parts

| Part | State | Pull request |
|---|---|---|
| A. Identity: an address per client, `whoami`, the Cloud assistants card | built | #708 |
| B. Mailboxes, replies as letters, `check_inbox` with a cursor | built | #703 |
| C. One access table, its editors, the migration | built | #710 |
| D1. Remove `read_replies`, once it is [hardly used](cloud-assistant-addresses/cleanup.md#d1-remove-read_replies) | open | |
| D2. Remove the names kept for older apps: [its gate](cloud-assistant-addresses/cleanup.md#d2-the-minapp-raise) is met | open | |

## Open decisions

- Whether `setNetworkRules` stays as the one way to edit one network's rows, or both editors move to `setAccessRules` (part of D2). No recommendation yet.

## Not doing

- An address per conversation: a client is one assistant.
- Waking a cloud assistant: MCP can't call a hosted one, so it reads its mail when the user next talks to it.
- Offering cloud assistants to other computers: a letter waits where it was written, and nothing crosses the network.
- End-to-end encryption of what they read and write: it passes through Codync's cloud and their provider, which is why their rows default to `deny` and need the account.
- Reserving the computer name `cloud`: the full address tells the two apart.

## Rollout

Each PR into `dev` on its own, through `after-code-change`, a minor bump each (and a `codync-network` bump in B):

1. **A: identity. Built.** Cloudflare Worker client and D1, `client` on calls and in the state pull, a reply list per client on the
   host (`Asker` per client instead of the shared `assistant`, "Message from ChatGPT" in bots' chats), `whoami`,
   the Cloud assistants card with rename and Forget on every client.
2. **B: mailboxes. Built** (codync-network 0.5.0; [mailboxes](../features/cloud-assistants.md#mailboxes)).
   `AgentKind::Cloud`, `x@cloud`, cloud mailboxes, `check_inbox` fan-out with the cursor (and
   the cursor for sessions), unread hints, replies as letters for assistants and sessions, `read_replies` as an alias.
   Where it differs from §2 and §7: a cloud read that passes no cursor is acknowledged by the assistant's next read
   (the "any later call when none passed"), so a lost cursor-less read isn't recovered, while a read that passed a
   cursor is acknowledged only by a later one naming its own cursor; a letter returned and unacknowledged counts as
   unread again after a minute (so hooks and the card tell of it), and goes a day after its second return; a cursor is taken by `check_inbox` and `read_replies` only (`list_bots`,
   `thread_list` and `thread_wait` already page with `cursor`); a session's reads are acknowledged only by its MCP
   server (`ack_inbox`), so a session whose MCP server is from before B sees each letter twice, the second marked
   `again`; the 30 days apply to cloud mailboxes only (session mail keeps its rules); the assistant answers into a session's inbox only a session that wrote to it (a link kept in memory, the
   newest 256); a call from a Cloudflare Worker that doesn't name the app (`client`, `address`, `label`) is refused; the
   Cloudflare Worker's `check_inbox` failure categories (`offline`, `timeout`, `old_host`) go to its log and the slot's
   `failed`, not PostHog (its PostHog path is for Codync Cloud machines only).
3. **C: one table. Built** ([access rules](../features/codync-network.md#access-rules)). `access_rules`, `read`, the migration, every client's rule editor and phone view, the aliases;
   [package 4](network-request-trust.md) is done by it. Best landed before #649 reaches `main`, so its three levels
   never ship as settings of their own; otherwise C migrates them as above.
   Where it differs from §3: turning cloud assistants on (and the `setAssistants` alias) gives `auto` (the Decisions,
   over §3's `ask`); #649 never reached `main`, so `setMcpAccess` and the `readOnly`/`full` wire words are gone
   outright (stored threads still read them); the migration gives no sender owner work (`allow`) and a session set
   to Read only can no longer message bots (`read` sends nothing); the bot switch's row names the bot's id, so a
   rename keeps it closed; `setAssistants` off sets the cloud rows aside (kv `access_rules_aside`) and on brings them
   back; the phones and the desktop list the cloud, session and app rows in one card, "Who may do what here", beside
   the account's Cloud assistants card.
4. **D: cleanup. Not started**: what to check, what to remove and in what order: [cleanup](cloud-assistant-addresses/cleanup.md).

## Analytics

- `assistant_client` `{action: registered | renamed | forgotten, client}` (Cloudflare Worker).
- `network_session` with `kind: cloud`: `posted`, `read`, `answered`, `dropped`, plus `acked` and `redelivered`
  for the cursor.
- `assistant_tool` `{tool, outcome}` (host, every principal), which also tracks `read_replies` for its removal.
- `access_migrated` `{rows by kind and level}` once; `access_rules_changed` replaces `network_changed`'s rule counts.
- Failure categories: `check_inbox` per computer (`offline`, `timeout`, `old_host`).

## Tests and end to end

- `cloud/test/assistant.test.ts`: the client from a token, names by domain, a clash, rename and retire, `check_inbox`
  fan-out across a new and an old host, the `waitSecs` cap, `client` passed through.
- Host units: a cloud mailbox (post, take, cursor, redelivery, limits), replies as letters, `read_replies` over them,
  `x@cloud` resolution with and without a computer named `cloud`, the rules for every sender kind, and a
  **migration matrix**: for every old setting and every (sender, bot, tool class), the new decision is never wider
  than the old one's widest path and never refuses what the old one allowed.
- `host/tests/network_e2e.rs`: two hosts; a bot on B writes `chatgpt@cloud`, the assistant reads it through B and
  answers with `replyTo` into the bot's turn; a cloud request through A to a bot on B under B's `cloud:` row; a letter
  without `meta.cloud` (an older A).
- Clients: Playwright (the Network page's rule groups, the Cloud assistants card, rename), Maestro (phones show the
  card and the rules read-only, rename), the terminal UI in tmux. Dev cloud: the Clerk test client "Codync MCP e2e"
  as in the 2026-10-26 check, two clients for two addresses.

## The rest of the design

- [Identity and mailboxes](cloud-assistant-addresses/identity-and-mailboxes.md): sections 1 and 2.
- [One access table](cloud-assistant-addresses/access-table.md): sections 3 to 6, the sender kinds, the wire and privacy.
- [Cleanup](cloud-assistant-addresses/cleanup.md): phase D.
