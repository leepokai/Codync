---
description: Read before you change the MCP connector for ChatGPT, Claude and other hosted assistants, or when one can't sign in or reach a bot.
---

# Cloud assistants (the Codync MCP connector)

A hosted assistant the user already talks to (ChatGPT, Claude on the web or phone, any MCP client) adds Codync as
a connector at `https://mcp.codync.dev/mcp`, signs in with the Codync account, and can then list the user's bots,
give one a task and read its reply. The bots run on the user's computers as always; the assistant reaches them
through the Codync cloud over the computer's relay socket, like public routine webhooks
([relay reference §7.9](../reference/remote-relay.md#79-cloud-assistantmcp-connector)). The reasons behind each
choice: [design](../design/codync-network.md#cloud-assistants).

## Contents

- [How it works](#how-it-works)
- [One address per assistant app](#one-address-per-assistant-app)
- [Mailboxes](#mailboxes)
- [Who can get in](#who-can-get-in)
- [Configuration](#configuration)
- [Verification](#verification)
- [Current limits](#current-limits)

## How it works

```
ChatGPT / Claude ──MCP over HTTPS──▶ mcp.codync.dev (cloud/ Cloudflare Worker)
                                     │  OAuth: Clerk issues a token for this URL, bound to the Codync account
                                     ▼
                         the account's computer's relay DO ──assistant.call──▶ codync-host
                                                          ◀─assistant.result──  (answers only if turned on)
```

- **Sign-in**: Clerk is the authorization server; the Cloudflare Worker is only the protected resource. The connector's
  401 names its metadata (`/.well-known/oauth-protected-resource/mcp`), which points at Clerk. Clients register
  with a Client ID Metadata Document (CIMD: ChatGPT and Claude do); dynamic registration (DCR) stays off, the
  MCP spec deprecates it. Tokens are JWTs with `aud` = the connector URL, and the Cloudflare Worker accepts no other
  audience, so a token Clerk issued for something else never works here.
- **Protocol**: Streamable HTTP with JSON answers and no sessions. Stateless clients (2026-07-28: version in each
  request's `_meta`, `server/discover`) and `initialize` clients (2025-03-26 to 2025-11-25) both work.
- **Tools**: `list_computers`, `whoami` and `set_name` (from the account, answered by the Cloudflare Worker), and `list_bots`,
  `send_message`, `check_inbox` and the deprecated `read_replies`, answered by the host (`list_bots` narrows by `query`
  and `kind`: `codync`, `claude-code`, `codex`, `terminal`, `other`). With several computers online, a listing asks
  each; a message needs `computer` then (also an answer, `replyTo`: it starts on the host that holds the letter).
  `send_message` returns at once; the bot's reply becomes a letter in the assistant's mailbox on that computer, read with
  `check_inbox` ([mailboxes](#mailboxes)), since nothing can wake a hosted assistant. `set_name` changes its address,
  only when the user asks (the same rename as the apps').
- **Worker tools**: the thread, routine and workflow tools of [MCP access](mcp-access.md) (`thread_launch`,
  `thread_wait`, `send_message` to `thread:<taskId>`, …), as the app's row in the computer's [access rules](codync-network.md#access-rules) (`cloud:<clientId>`, else
  `cloud:*`; Auto once cloud assistants are on), only on bots that row opens. `assistant.call` carries the OAuth `client` id, kept in the host's audit log. `thread_wait` waits
  at most 8 s here. A host that doesn't know a tool answers `unknown tool`, which the Cloudflare Worker turns into "update
  Codync on <computer>". The listing tools (`worker_capabilities`, `thread_list`, `routine_list`, `workflow_list`)
  ask every online computer when none is named; the rest need `computer`.
- **Tasks**: a client that declares the MCP Tasks extension on a call gets a task for a queued `send_message` (it
  completes with the reply letter) and for the worker tools that start work. It follows the task with `tasks/get`, or
  with `subscriptions/listen`, which streams `notifications/tasks` over SSE while the account's relay Durable Object
  stays hibernatable, fed by `assistant.task` frames the host pushes when tasks change. Others keep `check_inbox`:
  [MCP access: tasks](mcp-access.md#tasks).
- **Host** (`host/src/chat/team/assistant.rs`): the assistant messages bots like a bot does
  (`Back::Assistant`): it is asked in the bot's conversation with that app, named "ChatGPT" (the app's label; a call from a cloud too old to say
  which app it is is refused) and the reply becomes a letter in that app's mailbox here (at most 16 requests running
  per app, kept in memory only while they run). Which bots an app reaches and how far is its `cloud:` rows in the
  [access rules](codync-network.md#access-rules): a bot at `deny` (**Reachable by cloud assistants** off is
  `cloud:* → <bot> deny`) is left out of `list_bots` and refused by `send_message`, `read` lists it and refuses the
  message, and `ask`, `auto` or `allow` runs the bot's turn under that ceiling. Sessions on this computer have their own
  `session:` rows. `list_bots` also lists the bots the user's other
  computers in this one's network offer (`reviewer@laptop`), and `send_message` sends those a letter from
  `cloud-assistant@<this computer>` (`Node::set_senders`: it may send but isn't offered, so nothing elsewhere can
  ask it). The letter carries `meta.cloud` (the app's client id and address), and that computer holds it to the stricter of
  its `cloud:` rows and its row for this computer (`remote::take`); the outcome comes back as a letter in the same mailbox, and a refusal ends
  the request as failed with that computer's reason. The receiving bot answers it in its
  [conversation](groups-and-replies.md#two-bots-conversations) with that assistant, which its own chat links to. The relay session answers each call in a task of its own, so a listing that waits for the other
  computers doesn't hold up the phones on the same connection.

## One address per assistant app

Each OAuth client of the account (ChatGPT, Claude, Grok, …) is one assistant with its own address on the account,
never one per conversation ([why](../plans/cloud-assistant-addresses.md#decided)):

- **Key**: the client id Clerk puts in the token, which for a CIMD client is its metadata document's URL (checked
  2026-11-29 with Claude Code's document: `https://claude.ai/oauth/claude-code-client-metadata`, the same for every
  user). The Cloudflare Worker keys `assistant_clients` (D1) by account and that id.
- **Name**: from the URL's domain, never from what the client calls itself: `chatgpt.com`/`openai.com` →
  `chatgpt` ("ChatGPT"), `claude.ai`/`anthropic.com` → `claude`, `grok.com`/`x.ai` → `grok`, any other domain its first
  label (label: the domain; never a known app's bare name, so `chatgpt.example.dev` is `chatgpt-2`), a client registered
  in Clerk itself `assistant`. A second client from the same domain is
  numbered (`chatgpt-2`); an address once given is never given again (`assistant_retired`).
- **Where it shows**: `whoami` tells the assistant its address (`chatgpt@cloud`) and label. Every call carries
  `client`, `address` and `label` to the host, and `/v1/host/state` lists the account's assistants, which the host
  keeps (kv `cloud_assistant_list`) and shows as `cloudAssistants` in `networkView`. Every client's Network page shows
  them in a **Cloud assistants** card (name, `address@cloud`, domain), only while the account's cloud can be reached
  (not with the Codync cloud off or a private relay).
- **Rename and Forget**: from the card's `⋯` on any client (phones too: a name is the account's, not access; the
  terminal UI: `N`, then `g` lists them, `n` renames and `x` forgets the one picked), through
  the host's `renameAssistant` / `forgetAssistant`, which call `POST /v1/host/assistants/rename|forget`; the cloud
  tells every computer of the account (`cloud.changed`). A rename retires the old address; Forget deletes the row,
  and the app's next call registers it again under a new address.
- **A client id that changes** (if an app's id ever differs per install) shows as a second assistant
  (`chatgpt-2`), which the user can rename or forget.

## Mailboxes

Each assistant app has a mailbox on every computer of the account ([why](../plans/cloud-assistant-addresses.md#decided)):
a session-like record of kind `cloud` (`AgentKind::Cloud`) keyed `cloud:<clientId>` in `network_sessions`, under
its account address, with its letters in `network_mail` beside the sessions' (`host/src/network/sessions/cloud.rs`).
It is made from the pulled list and from each call (which may come before the pull), follows a rename and goes, with
its letters, when the account forgets the assistant. Never offered to a network, listed as a session or forgotten
for being unseen.

- **Address**: `chatgpt@cloud`. `x@cloud` (no `.network`) always means the assistant; a computer called `cloud` is
  `x@cloud.<network>`, which listings always show for it. The host keeps the address in `network_handles` (owner
  `cloud:<clientId>`, `Network::claim`) unless a bot or session here already has it: a bare name then means that one
  (bots, then sessions, then cloud assistants, all here, before a bot of that name on another computer, which
  `name@computer` reaches), and `x@cloud` still the assistant.
- **Who writes**: this computer's bots and external sessions, with `send_message` to `bot:chatgpt@cloud` (or the bare name when
  nothing else here has it); `list_bots` lists the assistants as `kind: cloud` rows ("reads its mail when the user
  next talks to it"). Writing is always allowed, whatever the Cloud assistants switch says: not a setting
  (`chat/team/cloud_mail.rs`); the sender is told the letter goes through Codync's cloud to the assistant when it
  reads it. Nothing crosses to other computers: a letter waits on the computer it was written on. The assistant's
  answer (`replyTo`) reaches a bot as its reply turn, read at the assistant's `cloud:` row (as a session's answer is at
  the session's), and a session in its inbox (only to a session that wrote to it; that link is kept in memory, the
  newest 256).
- **Bots' replies** to the assistant's requests (and to a session's) are letters too: from the bot's address,
  `replyTo` the request, `status` `completed`, `failed` or `cancelled`. Until that letter is there the request shows as
  running (`queued` or `sent`), so nothing says how it ended before its words can be read. `read_replies` stays as a
  deprecated alias: the requests still running, then those reply letters, acknowledged like `check_inbox`'s. Both, and a
  [task](mcp-access.md#tasks)'s result, say that a reply isn't the user's words (`mailbox::NOT_THE_USERS`).
- **Reading** (`check_inbox`): the Cloudflare Worker asks every online computer at once and merges
  `{computers: [{computer, count, letters, more, cursor}], cursor}`; `computer` narrows it. A computer whose Codync
  doesn't know the tool says "update Codync on <computer>" in its slot. At most 20 letters and 128 KiB per
  computer (`more` for the rest), `waitSecs` at most 8 (the relay's call allows 10).
- **No lost mail** (`network/sessions/inbox.rs`): a read returns a `cursor`, and its letters stay until a later read
  passes it back (the Cloudflare Worker joins every computer's into one; each host ignores the others'), or, for a read made
  without a cursor, until the next read (so a lost cursor-less read isn't recovered). Letters returned and never
  acknowledged count as unread again after a minute, come back once with the next read, marked `again`, and go a day
  after that. A session's MCP server acknowledges for it once it wrote the result (`ack_inbox`), so a read that
  reaches the host sooner gets the same letters once more.
- **Kept** on the host's disk in plain text, like session mail: 100 letters per assistant per computer (the oldest
  dropped first), unread ones for 30 days. The limits hold without a read: every read, new letter and count first lets
  go of what is past its time (`inbox::expire`), so an assistant that never reads again keeps no older mail. A
  mailbox lasts while the account lists its assistant: a state pull drops the ones its list lacks, except one made
  after that pull started (a new assistant's first call can beat the list), and a change of account drops them all,
  with the requests whose replies would go there, so the next account's same app starts empty.
- **Unread**: every host result says `you` (`chatgpt@cloud`) and `unread` on this computer; a fan-out sums them over
  the computers that answered. The Cloud assistants card shows the count per assistant (`unread` in
  `cloudAssistants`), never the letters.

## Who can get in

The cloud sees these calls in plain text, and a bot can run anything on its computer, so the computer decides:

- **Off by default.** The **Cloud assistants** switch on the computer turns it on for that computer: the desktop
  app (the Computers page, beside the account rows, shown while the computer is in the account) and the terminal
  UI's network sheet (`N`, then `a`), or `codync-host cloud --assistants on`. It turns on only while the computer
  is in a Codync account (`setAssistants` refuses otherwise, or says the account isn't known yet when no state pull
  worked on this connection; off always works), and a state pull with no owner turns it off, so the account the
  computer joins next is asked again. A computer reached through the network needs this too: its own switch decides
  its letters. All go through the local API
  `setAssistants`, loopback only. The setting is the `assistants` field of `cloudStatus` and of `networkView`, which
  phones read (they show it in the network sheet and can't change it); the `network` event carries a change. The
  view's `assistantsAvailable` says whether the computer is in a Codync account: the terminal UI and the phones show
  the switch only then, as the desktop app does.
- **Only the computer's own account.** The Cloudflare Worker routes a call only to computers the token's account owns, and
  the host checks the call's account against its owner again.
- **Not on a private relay**: it has no accounts, so the host ignores `assistant.call` there.
- Revoking: turn it off on the computer, or remove the connector's access in the Codync account (Clerk).

## Configuration

| Where | What |
|---|---|
| `cloud/wrangler.toml` | custom domains `mcp.codync.dev` (main) and `dev-mcp.codync.dev` (dev) on the same Cloudflare Worker; `ASSISTANT_LIMITER` 120 requests per account per minute |
| Clerk (each instance) | Agents → MCP server: the connector URL (`https://mcp.codync.dev/mcp`, dev `https://dev-mcp.codync.dev/mcp`) with public clients allowed. OAuth applications → Settings: CIMD on (any compatible client), DCR off, PKCE required, JWT access tokens with audience |
| Cloudflare zone | the configuration rule "API hosts: no Browser Integrity Check" lists both MCP hosts: assistants' servers call without a browser user agent |

Clerk's MCP server page re-runs its public checks (401 challenge with scopes, resource metadata, discovery); all
pass on both instances. A local check of a deployment:
`curl -i https://mcp.codync.dev/mcp` → `401` with `WWW-Authenticate: Bearer resource_metadata=…, scope=…`.

## Verification

- `cloud/test/assistant.test.ts`: discovery, token checks (missing, app session, other audience), both protocol
  eras, routing to one or several computers, refusals, a host going away; `HostCalls` timing out.
- `cloud/test/assistant.test.ts`: `check_inbox` across a new and an old host, the `waitSecs` cap, the cursor passed
  on, summed unread hints, `set_name`.
- `host/src/chat/team/assistant/tests.rs`: the switch, the account check, a real bot turn and its reply letter,
  `read_replies` over it, each app's replies in its own mailbox, a bot and a session writing to `chatgpt@cloud` and
  getting its answers, a bot that keeps its name; `host/src/network/sessions/inbox.rs`: cursors, redelivery, limits;
  `host/src/remote/assistants.rs`: the pulled list and its mailboxes; `host/tests/network_e2e.rs`: a computer
  called `cloud`.
- `apps/maestro/cloud-assistants.yaml` on both phones, in CI too: the Network sheet's rows and waiting letters, Rename and
  Forget, over a stand-in cloud (`cloud-assistants-setup.mjs`). `apps/desktop/e2e/cloud-assistants.spec.ts` walks the same
  on a sandbox's own local cloud (`--local-cloud`), which CI doesn't start, so no CI job runs it.
- `cloud/test/assistant.test.ts` (tasks): ids named for their computer, `tasks/get`/`update`/`cancel`, `-32021`, a
  listen stream ended by a pushed completion.
- End to end (dev, 2026-10-26): a scratch host claimed by the Clerk test user `cloud-e2e+clerk_test@example.com`
  (code `424242`), assistants on; an OAuth client run with the dev test client "Codync MCP e2e" (public, redirect
  `http://127.0.0.1:8976/callback`) signed in on Clerk's page, got an `at+jwt` for `https://dev-mcp.codync.dev/mcp`,
  and listed the computer and its bots, messaged a Claude bot and read its reply ("pong").

## Current limits

What lifts them, and in what order: [what's left](../plans/codync-network-next.md).

| Limit | Why, and what lifts it |
|---|---|
| Hosts before 2.28.0 don't answer (`assistant.call` is ignored, the call times out after 10 s) | the host side ships in 2.28.0 |
| Only computers in the account that use the Codync relay; a private relay has no accounts | by design: the account is how the cloud knows whose computer it is |
| No hidden bots or groups | the same visibility rule as `list_bots` for bots |
| No callback when a reply is ready, except to a client that listens to its task | MCP can't wake a hosted assistant; it calls `check_inbox`, polls `tasks/get`, or holds a `subscriptions/listen` stream ([tasks](mcp-access.md#tasks)) |
| Letters and replies on the host's disk in plain text (100 per assistant, 30 days), and read through the cloud | the cost of replies that survive a restart ([why](../plans/cloud-assistant-addresses.md#decided)) |
| A bot on another computer can't write to an assistant | by design: a letter waits where it was written |
| A session's letter to an assistant can be answered only until the host restarts | the link is kept in memory; persist it if that loses answers in practice |
| 120 requests per account per minute (`ASSISTANT_LIMITER`) | Cloudflare Worker rate limit |
| Revoking: off on the computer is immediate; removing the connector or its grant in Clerk leaves an issued JWT valid until it expires (Clerk's `expires_in`, a day) | JWT access tokens are checked locally; opaque tokens (Clerk setting) would revoke at once at the cost of a Clerk call per request |
| No self-hosted connector: it lives in Codync's `cloud/` Cloudflare Worker | the only self-hosted path is running the whole `cloud/` Cloudflare Worker with your own Clerk and pointing the host at it with `CODYNC_CLOUD_URL` (no relay token); a lighter self-hosted connector needs its own OAuth server |
| Not end-to-end encrypted | a hosted assistant can't hold a device key; documented in Privacy |
| Worker tools act at most at the computer's cloud level (Auto by default) and never answer approvals | [MCP access](mcp-access.md#levels) |
