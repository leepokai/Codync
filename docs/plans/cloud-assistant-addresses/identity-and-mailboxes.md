---
description: Read when you ask why a cloud assistant's address belongs to the account, or why its letters wait on the computer they were written on.
---
# Cloud assistants: identity and mailboxes

Part of [cloud assistant addresses](../cloud-assistant-addresses.md). Designed on 2026-11-29 and kept as written: "today" is before it was built. How it works now: [one address per app](../../features/cloud-assistants.md#one-address-per-assistant-app) and [mailboxes](../../features/cloud-assistants.md#mailboxes); where it was built differently: [rollout](../cloud-assistant-addresses.md#rollout).

## Contents

- [Today, and what's wrong with it](#today-and-whats-wrong-with-it)
- [1. Identity: one address per connector client](#1-identity-one-address-per-connector-client)
- [2. Mailbox](#2-mailbox)

## Today, and what's wrong with it

- Every hosted assistant is one sender: `assistant` in a bot's chat ("Message from Cloud assistant"),
  `cloud-assistant@<computer>` on the wire. ChatGPT and Claude share one reply list on each host.
- Nobody can write to an assistant: a bot or a session has no address to answer or to tell it something later. An
  assistant learns of a reply only by calling `read_replies`, and the replies live in host memory (newest 50, gone on
  restart).
- Who may do what is spread over four settings: the computer's **Cloud assistants** switch (kv `cloud_assistants`),
  each bot's **Reachable by cloud assistants**, #649's `mcpCloudAccess` (worker tools, Read only by default) with
  `mcpMaxAccess` above it, and the network rules (for letters the assistant sends through another computer, which
  that computer checks against its switch and the bot's flag, `remote::take`). [Requests from other
  computers](../network-request-trust.md) package 4 planned a fifth (an assistant level beside the switch).

## 1. Identity: one address per connector client

**Decision**: an address per OAuth client of the account (ChatGPT, Claude, Grok, …), never per conversation. All of
the user's ChatGPT conversations are `chatgpt@cloud`.

- **Key**: the OAuth client the Clerk token was issued to (`verifyAssistant` returns `{user, client}`). Checked
  2026-11-29 on the dev Clerk with a real Claude CIMD sign-in (Claude Code's metadata document): Clerk's `clientId` is
  the metadata URL itself (`https://claude.ai/oauth/claude-code-client-metadata`), the same for every user, so the
  Cloudflare Worker keys the assistant by `(account, clientId)`. ChatGPT wasn't signed in on the test browser; OpenAI's docs say
  its CIMD URL is `chatgpt.com/oauth/…/client.json`, one per MCP server. Should it differ per connector install, a
  reinstall shows as a second assistant (`chatgpt-2`) the user can rename or forget; the ChatGPT check runs in A's dev
  e2e once a ChatGPT sign-in is available. The label comes from the known-domain table (or the bare domain), never from
  the document's `client_name`, so nothing is fetched.
- **Name**: derived from the client's **domain**, never from `client_name` (a client could call itself "ChatGPT").
  A short table of known domains (`chatgpt.com`/`openai.com` → `chatgpt`, `claude.ai`/`anthropic.com` →
  `claude`, `grok.com`/`x.ai` → `grok`), otherwise the domain's first label through `network::handle`, `assistant`
  when nothing is left. Shown as `chatgpt@cloud`, labelled "ChatGPT (chatgpt.com)" in the apps.
- **Where the name lives**: in the account, so it is the same on every computer: D1
  `assistant_clients(owner_user_id, client_id, address, label, domain, created_at, last_seen_at)`, unique on
  `(owner_user_id, address)`, and `assistant_retired(owner_user_id, address)`. The Cloudflare Worker assigns it on the client's
  first call, numbered on a clash (`chatgpt-2`, a second client from the same domain), and never gives a retired one
  out again (like a session's address). Per-host names would differ between computers (each host's
  `network_handles` holds different bots), which is why the account, not a host, owns this one fact.
- **Hosts learn the list** from the state pull (`/v1/host/state` gains `assistants: [{clientId, address, label,
  domain}]`, refreshed on `cloud.changed`) and from each call (`assistant.call` gains `client`). Each host reserves
  the addresses in `network_handles` (owner `cloud:<clientId>`), so no new bot takes `chatgpt` and a bare name stays
  unambiguous. A bot that already had that address name keeps it: a bare `chatgpt` names the bot (bots, then
  sessions, then cloud assistants, as `team::names_bot` already orders bots before sessions).
- **`@cloud`** (decision 2): not a computer. Cloud addresses are `x@cloud` and never carry a `.network`; a bare
  `@cloud` always means the cloud assistant, resolved on the host that reads it to that host's own mailbox for it
  (section 2). The computer name `cloud` isn't reserved: a computer may still be called `cloud`, and is then
  addressed `x@cloud.<network>`, which lists always show for it.
- **Kind**: a new `AgentKind::Cloud` (`cloud`), not `grok`, which means local Grok sessions. Older computers read it
  as `other`. `list_bots` lists the account's assistants as `kind: cloud` rows to bots and sessions (status: "reads
  its mail when the user next talks to it").
- **Seeing and renaming**: every client's Network page gets a **Cloud assistants** card: each assistant's label,
  address and domain (the unread count comes with B; never letter text). Rename and Forget are host methods
  (`renameAssistant`, `forgetAssistant`, any paired device, phones included: decision 6), which call the Cloudflare Worker as the
  computer (`POST /v1/host/assistants/rename|forget`, Sig(host), the computer's own account): every client, the
  terminal UI included, reaches them the same way without a Clerk session of its own. A name isn't access, and access
  rules key on the client id (section 3), so a rename changes no permission. The old address is retired. The assistant itself may call `set_name` (only when the user asks, as
  for sessions). **Forget** deletes the row and, on each host at its next state pull, the mailbox; its address stays
  retired. Removing the connector in ChatGPT or revoking it in Clerk stops calls but forgets nothing.

## 2. Mailbox

**Decision**: letters to an assistant wait on the computer they were written on, persisted like a session's mail;
`check_inbox` asks every online computer, like `list_bots`.

- **Store**: an assistant is a session-like record of kind `cloud` (key `cloud:<clientId>`, tier `pull` for good,
  never `temporary`) in `network_sessions`, its letters in `network_mail`: the same code (`Sessions::post`,
  `take`, `unread`, `mailbox::frame` with its random boundary). Not forgotten while the account lists it.
- **Who writes there**: a bot or session on that computer with `message_bot` to `chatgpt@cloud` (or a bare address);
  bots' **replies** to the assistant's requests (below). A bot on another computer can't write to it: the letter
  stays on the computer that wrote it, and nothing crosses the network. Writing is always allowed, not a setting (decision 8): the access table governs only what this computer
  enforces as a receiver, and an assistant's mailbox is read from the cloud, so there is no `to: cloud` row. The
  sender's result says where the letter goes ("goes through Codync's cloud to ChatGPT when it reads it"). Turns
  under a ceiling can't call `message_bot` already.
- **Reading across computers**: the Cloudflare Worker's `check_inbox` asks every online computer at once and merges
  `{computers: [{computer, letters, more}]}`, as it does for `list_bots`; `computer` narrows it. Each letter says
  where it waits. Answering a letter (`message_bot` with `replyTo`) needs that `computer` when several are online,
  since the answer must start on the host that holds the request.
- **No lost mail**: today `check_inbox` counts letters read as it returns them, and a cloud call can die after the
  host answered (the 10 s relay timeout, the provider dropping it). So a read returns a `cursor` and the letters stay
  until a later `check_inbox` (or any call) passes it back; letters returned but never acknowledged come back once
  marked `again: true`, and go after a day. `codync-host mcp network` acknowledges for its session itself once it
  wrote the result, which also fixes the `ponytail:` note in `mailbox::check_inbox`.
- **Limits**: 100 letters per assistant per computer (`MAIL_MAX`, oldest dropped, a dropped request's sender told
  as now); unread letters go after 30 days; over the cloud a read returns at most 20 letters and 128 KiB per computer
  (`more` for the rest); `waitSecs` at most 8 over the cloud (it shares the 10 s call timeout, like #649's
  `thread_wait`), 50 locally, waiting on every computer at once.
- **Unread hints**: every host result already carries `you` and `unread` for sessions (`mailbox::with_notice`);
  cloud results get the same from each host that answered, and the Cloudflare Worker sums them over that call's computers. A
  call to one computer can't see the others' counts: the hint says "on this computer", and `check_inbox` with no
  computer is the full count. The relay DO stores nothing for this (it would keep Durable Objects busy).
- **Retention, decided**: this reverses "replies in memory, kept off disk". Letters and replies are on the host's
  disk in plain text, as session mail already is and as the bot's own chat already holds every reply. In return,
  replies survive a restart and the 50-reply limit goes.

### Replies as letters; `read_replies` deprecated

- When a bot finishes a request from an assistant or a session (`Back::Assistant`, `Asker`), its reply becomes a
  letter in the asker's mailbox: `from` the bot's address, `replyTo` the request's id, `status` `completed`,
  `failed` or `cancelled`. `message_bot` says "the reply comes to your inbox". The in-memory `Replies` keeps only
  what's running (queued, sent), for the 16-running limit and status.
- `read_replies` stays as an alias: it returns the running requests plus the reply letters, acknowledged like
  `check_inbox`'s (by a later call that passes its `cursor`, or any later call when it passes none), so a lost
  response loses nothing and an acknowledged reply never shows twice. Its description says it's deprecated. The Cloudflare Worker and
  `agentCall` count it (`assistant_tool`, below); it is removed from both tool lists after one release in which it
  is under 5% of `check_inbox` calls for four weeks. Tools aren't app-facing, so no `minApp` change.
