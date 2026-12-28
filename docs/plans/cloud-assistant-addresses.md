# Cloud assistants on the Network: addresses, mailboxes, one access model

Status (2026-11-30): approved with the owner's answers below (Decisions); built in the rollout order A → B → C → D, one
PR each into `dev`. **A, B and C are built and merged into `dev`** (#708, #703, #710), their deviations listed under each rollout item; **D (cleanup) waits on its gates** ([§10](#10-d-cleanup-not-started)). The owner decided that cloud assistants (ChatGPT, Claude on the web,
Grok, any hosted MCP client on `mcp.codync.dev`) get a Network address and a mailbox, like coding agents' sessions
already do. This page is phase 1: the design and the order to build it in. Read first: [cloud
assistants](../features/cloud-assistants.md), [codync-network](../features/codync-network.md) (sections "Coding agents'
sessions" and "Who reaches this computer's bots"), [design](../design/codync-network.md#cloud-assistants), [relay
§7.9](../reference/remote-relay.md#79-cloud-assistantmcp-connector). It builds on PR #649 (worker tools, per-app tokens
`cdy_mcp_…`, the levels `mcpLocalAccess` / `mcpCloudAccess` / `mcpMaxAccess`), which is still open.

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
  computers](network-request-trust.md) package 4 planned a fifth (an assistant level beside the switch).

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

## 3. Permissions: one table

**Decision**: one rules table per computer, keyed by sender, replacing the Cloud assistants switch, the per-bot
cloud flag and #649's three levels. The network rules are its rows for other computers.

- **Rows**: `{from, to, access}` in kv `access_rules` (`network/saved.rs` moves each network's rules in, tagged
  with its network; `Node::set_rules` still gets that network's rows, so the crate doesn't change). `from` is one of:
  `cloud:*`, `cloud:<clientId>` (shown as its address); `session:*`, `session:<address>`; `app:<id>` (#649's
  token apps); `<agent>@<computer>` with its network, as today. `to` is a bot or session address, or `*`. First
  match wins, as today; within a kind, specific rows sort before `*`.
- **One scale**: `deny < read < ask < auto < allow`. `read` is new: list and read (`list_bots`, `thread_list`,
  `thread_read`, `thread_wait`, `worker_capabilities`), send nothing. #649's `readOnly` is `read` and `full` is
  `allow`. A level means the same on every path: `message_bot` runs the bot's turn under it as a ceiling (the
  [ceilings](../features/codync-network.md#ceilings-auto-and-ask) already built; `allow` = as the bot is set),
  `thread_launch` and the other worker tools act at it. Routines, workflows and picking modes stay behind `allow`
  plus #649's per-app scopes. Each row kind offers only the levels it can take, sent with the rows (as `sessions::LEVELS`
  does): computers `deny`/`ask`/`auto`/`allow`, session mailboxes `deny`/delivered (a session can't be held to a
  ceiling), cloud and apps all five.
- **A cloud letter through another computer** keeps `cloud-assistant` as its sender on the wire, so older computers
  still apply their switch, and adds `meta.cloud: {client, address}`. A newer receiving computer applies its
  `cloud:` rows for that client **and** its row for the sending computer; the stricter wins (what package 4
  planned). The sending computer is a member, so its word for the client is as good as its word for any of its
  agents.
- **Defaults** (no row), chosen so a new user's inbound rules just work (owner, 2026-11-29): `auto` wherever a
  sender can be held to it. `session:*` `auto`; a new token app `auto`; computers the network's default (`auto`);
  `cloud:*` `deny` while cloud assistants are off or the computer isn't in the account, and turning them on sets
  `cloud:* → * auto`. No default is ever `allow` for anything that can be held to a ceiling: `allow` exists only on a
  row the user set to it.
- **Where `auto` can't hold**, the owner's answers:
  - **Letters into a session's mailbox** are delivered by default: a session can't be held to a ceiling, so its own
    agent settings govern what it does with a letter. The one exception where a level means "delivered" (session
    mailbox rows offer `deny` and delivered).
  - **A bot whose agent can't be held to `auto`** (no mode careful enough) runs a request from a sender at `auto`
    as `ask` instead: every request is an approval card on the user's devices, never a refused turn. Turning cloud assistants on in the desktop app or the terminal sets `cloud:* → * ask`. The account
  invariants stay on the cloud rows: above `deny` only while the computer is in the Codync account
  (`assistantsAvailable`), and a state pull with no owner resets them to `deny`, so the next account is asked again.
- **No separate cap** (decision 3): `mcpMaxAccess` goes; the table is the one place to look.
- **Who edits**: the table is loopback only (`setAccessRules`, desktop app and terminal), like the network rules.
  Phones show it read-only on the Network page, grouped Cloud assistants / Sessions on this computer / Apps / each
  network's computers. The bot editor's **Reachable by cloud assistants** switch stays on every client as a view of
  one row (`cloud:* → <bot> deny`): any paired device may add or remove that row only, as it may flip the switch now.
- **Migration**, once at the first start of the new host (kv `access_migrated`), never widening what a sender could
  already do on some path, and never producing `allow` (decision 1). Every row is a cap on what the user's settings
  allowed: migration never raises a level.

  | Today | Becomes |
  |---|---|
  | Cloud assistants off | nothing (`cloud:*` defaults to `deny`) |
  | Cloud assistants on | `cloud:* → * auto` (decision 1; #649's levels never reached `main` and default to Auto there, so they don't lower it) |
  | A bot with Reachable by cloud assistants off | `cloud:* → <bot> deny`, before the `*` row |
  | Sessions here | `session:* → * auto`, the default (a lower `mcpLocalAccess` the user set on `dev` carries over) |
  | #649 apps | `app:<id> → * min(level, auto)`, and `allow` only for an app the user explicitly set to Full |
  | Each network's rules | moved as they are, tagged with the network |

  The old kv keys stay until the cleanup phase. `access_migrated` reports the counts.
- **Older apps**: the host keeps sending `assistants` (any `cloud:` row above `deny`), `reachableByAssistants` per
  bot and each network's `rules`; an older desktop's `setAssistants off` puts the `cloud:` rows aside (kv, a client's own
  included) and leaves `cloud:* → * deny`, and `on` brings back the rows put aside, or `cloud:* → * ask` when there
  are none, so off and on again restores what was there (tested with an older desktop); an older phone's bot switch writes the bot's row. An older app shows `read` as Deny, never
  wider (the rule that already holds for new levels). No `minApp` raise until the cleanup phase.

## 4. One principal model

Every sender is an **agent with an address, a mailbox and a level** on each computer:

| | Address | Mailbox | Level from | Hears of mail |
|---|---|---|---|---|
| Codync bot | `reviewer@desk` (`network_handles`) | its chat (letters start turns) | rows for its computer (from elsewhere) | starts a turn |
| Session here | `api-claude@desk` (`session:<key>`) | `network_mail` | `session:` rows | pull, turn or push tier |
| Token app (#649) | its app name (`app:<id>`), not on the Network | none (it polls `thread_wait`) | `app:<id>` row | — |
| Cloud assistant | `chatgpt@cloud` (account) | `network_mail` on each computer | `cloud:` rows | pull only |

What stays different for cloud assistants:

- **Never woken**: tier `pull` for good; MCP can't call a hosted assistant. Senders are told it reads its mail when
  the user next talks to it.
- **Not end-to-end encrypted**: what it reads and writes passes through Codync's cloud and its provider; the only
  sender kind the cloud can read. That's why its rows default to `deny` and need the account.
- **Several mailboxes**: one per computer, merged by the Cloudflare Worker, where every other agent has one.
- **Not offered to other computers**: nothing elsewhere can write to it; a computer's own agents can.

## 5. Wire, protocol and compatibility

- **Cloudflare Worker** (`cloud/src/routes/assistant.ts`, `auth.ts`): `verifyAssistant` returns the client; the D1 tables
  and migration above; `client` added to `POST /internal/assistant` and `assistant.call` (§7.9, both languages of
  the relay reference); new tools `whoami`, `check_inbox` (fan-out, `waitSecs` ≤ 8, `cursor`), `set_name`;
  `read_replies` marked deprecated; `GET`/`PATCH`/`DELETE /v1/assistants` for the apps; `assistants` in
  `/v1/host/state`. Deployed by hand (`deploy:dev` after the merge into `dev`, `deploy:main` from the release PR's gated head right before the merge into `main`, which `release-pr` does: [releasing cloud changes](../guides/environments-and-deployment.md#releasing-cloud-changes)).
- **Host API**: `networkView` gains `assistants` (address, label, domain, last call, unread) and the grouped
  `accessRules` with their `levels`; `setAccessRules` (loopback). `setNetworkRules` stays, replacing one
  network's rows (the network rule editors use it); `setAssistants` stays as an alias until cleanup.
- **Crate**: `AgentKind::Cloud` (one minor `codync-network` bump); `cloud` stays a name a computer may take. Letters:
  `meta.cloud` only (host level; under `MAX_META`).
- **Mixed versions**: the Cloudflare Worker ships first. An older host ignores `client` and keeps answering for the shared
  `assistant`; one that answers `unknown tool` to `check_inbox` or `whoami` shows as "update Codync on <computer>"
  in that computer's slot while the others answer (#649's mapping). An older computer in the network sees
  `cloud-assistant@desk` and its switch, as now. No `minApp` change in phases A–C.

## 6. Privacy

- D1 gains, per account, each assistant's client id, address, label, domain and last call: no content. The privacy
  page and the manual's Cloud assistants page say so.
- Letters to an assistant are read by Codync's cloud and the assistant's provider when it reads them; the sending
  agent's result says so.
- Labels are the client's own claim; the apps always show the domain next to them, and names come from the domain.
- Analytics never carry letter text, addresses or labels; only the client's family (`chatgpt`, `claude`, `grok`,
  `other`).

## 7. Analytics

- `assistant_client` `{action: registered | renamed | forgotten, client}` (Cloudflare Worker).
- `network_session` with `kind: cloud`: `posted`, `read`, `answered`, `dropped`, plus `acked` and `redelivered`
  for the cursor.
- `assistant_tool` `{tool, outcome}` (host, every principal), which also tracks `read_replies` for its removal.
- `access_migrated` `{rows by kind and level}` once; `access_rules_changed` replaces `network_changed`'s rule counts.
- Failure categories: `check_inbox` per computer (`offline`, `timeout`, `old_host`).

## 8. Tests and end to end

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

## 9. Rollout

Each PR into `dev` on its own, through `after-code-change`, a minor bump each (and a `codync-network` bump in B):

1. **A: identity.** Cloudflare Worker client and D1, `client` on calls and in the state pull, a reply list per client on the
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
4. **D: cleanup. Not started**: both of its parts wait on conditions that can't hold yet (2026-11-30). What to
   check, what to remove and in what order: [§10](#10-d-cleanup-not-started).

## 10. D: cleanup (not started)

A–C kept the old names working so that apps and hosts from before them go on working. D removes them in two parts,
each its own PR into `dev` through `after-code-change`, each started only once its gate holds. Until then nothing here is
done, and nothing else depends on it.

### D1: remove `read_replies`

**Gate**: in a release that has B, `read_replies` is under 5% of `check_inbox` calls for four weeks in a row. The
host counts every call in `assistant_tool` (`tool`, `caller`, `outcome`; [analytics
events](../reference/analytics-events.md)). In PostHog (SQL):

```sql
SELECT toStartOfWeek(timestamp) AS week,
       countIf(properties.tool = 'read_replies') AS read_replies,
       countIf(properties.tool = 'check_inbox') AS check_inbox,
       round(100 * read_replies / greatest(check_inbox, 1), 1) AS pct
FROM events
WHERE event = 'assistant_tool' AND timestamp > now() - INTERVAL 6 WEEK
GROUP BY week ORDER BY week
```

Too few calls to judge (a handful a week) counts as not yet: wait, don't remove on noise.

**Remove** (tools aren't app-facing: no `minApp` change, no version gate):

- Cloudflare Worker: the `read_replies` entry in `cloud/src/routes/assistant-tools.ts` and its name in `FAN_OUT`; its tests in
  `cloud/test/`. Deploy `dev` after the merge (`cloud/` changed).
- Host: `host/src/chat/team/assistant/replies.rs` (`read_replies`), its arm in `assistant.rs` (`"read_replies" =>`)
  and its entry in the tool list there; the name in `chat/team/control/access.rs` (the Messages class) and in
  `host/src/mcp.rs` (`reads`, the acknowledging tools); the `read_replies` mentions in `network/sessions.rs` and
  `sessions/inbox.rs` (the reply letters stay: `check_inbox` returns them with `replyTo` and `status`).
- An old caller then gets `unknown tool`, which the Cloudflare Worker already turns into a message; nothing else to handle.
- Docs: this plan (D1 Built), `docs/features/cloud-assistants.md`, relay §7.9 (both languages),
  `docs/reference/analytics-events.md` (`assistant_tool` no longer "tracks `read_replies`"), the manual's Cloud
  assistants page if it names the tool.

### D2: the `minApp` raise

**Gate**: an app release with C is live on **both** the App Store and Google Play, and the raise is held by the
[release gate](../reference/compatibility.md) like every `minApp` raise. Raise `MIN_APP` in `host/src/compat.rs` to
the first app version that has C, and write its line in compatibility.md (what an older app would get wrong).

**Order**: today's clients still use some of these, so the change moves them first, in the same PR:

| Old name | Who still uses it (2026-11-30) | Move it to |
|---|---|---|
| `setAssistants` | desktop Computers page switch (`store/cloud.ts`, `ComputersView.tsx`), terminal UI network sheet (`tui/manage/network.rs`), `codync-host cloud --assistants` (`cloud_cli.rs`) | a `cloud:* → *` row through `setAccessRules`; keep the *set aside / bring back* behavior (`access/switches.rs`) if the switch stays, else drop it with the switch |
| `setNetworkRules` | desktop network rule editor (`store/network.ts`), terminal UI (`tui/manage/network_rules.rs`); the host builds that network's rows (`access::set_network`) | either keep it as the one way to edit one network's rows (it is not only an alias since C's review) and just drop "alias" from the docs, or move both editors to `setAccessRules`: decide in D2 |
| `networkView.assistants` | desktop bot editor (`BotEditorView.tsx` shows the switch only when it's true) | the access view (any `cloud:` row above Deny) |
| bot `reachableByAssistants` | every client's bot editor (desktop, iOS `Bot.swift`/`Models.swift`, Android `BotDraft.kt`/`HostClient.kt`, terminal UI `tui/app/bot.rs`); host `hub/sync.rs` derives it from the table, `hub/bots.rs` writes the row | the bot's `cloud:* → <bot> deny` row. If the per-bot switch stays (likely: phones may flip it, §3), keep the field as the table's view and drop only `BotConfig.reachable_by_assistants` (`store/model.rs`), which nothing reads after migration |
| each network's `rules` in `networkView` | older apps only | drop |

**Then remove**:

- Host: the `setAssistants` and (if decided) `setNetworkRules` arms in `api/remote.rs` / `api/network.rs`, their
  entries in `api/devices.rs` and `analytics/observe.rs`; the alias wording in `chat/team/assistant.rs`
  (`setAssistants`) and `analytics/event.rs`.
- Old kv keys: `cloud_assistants`, `mcp.maxAccess`, `mcp.localAccess`, each app's `access` in `mcp.clients`, each
  saved network's `rules`. **Keep `access/migrate.rs`**: a host can still update straight from a version before C,
  and it reads these keys once. So D2 doesn't delete the reader; it makes the migration delete each old key right
  after it has written the table (and a one-time pass deletes them on hosts that migrated already, when
  `access_migrated` is set). Dropping `migrate.rs` itself waits until no supported host predates C.
- The `readOnly`/`full` serde aliases on `Level` (`host/src/access.rs`) stay while stored threads may say them;
  remove them only with a one-time rewrite of stored threads, or leave them.
- Cloudflare Worker: the connector schema still says `readOnly`/`ask`/`auto`/`full` (`LIMIT` and `approval` in
  `cloud/src/routes/assistant-tools.ts`). Switch to `read`/`allow` (with `ask`, `auto`) only once hosts before C
  are gone, since they know only the old words and the Cloudflare Worker ships first; hosts from C on accept both. Check the
  host versions still calling the Cloudflare Worker before switching.
- Tests: the older-app cases (`a_table_saved_as_shown_keeps_the_older_switch_working`,
  `the_older_switch_puts_the_cloud_rows_aside_and_brings_them_back` in `access/tests.rs`, the `set_assistants` cases in
  `remote/owner.rs`) go with what they test.
- Docs: this plan (D2 Built), `docs/features/codync-network.md` (Access rules: no aliases),
  `docs/features/cloud-assistants.md`, `docs/features/mcp-access.md`, relay §7.9, compatibility.md, and the manual
  pages that mention the Cloud assistants switch.

## Decisions (owner, 2026-11-29)

1. Defaults are `auto` wherever a sender can be held to it, for ease of use; no default and no migration is ever
   `allow` for anything that can be ceilinged (owner, 2026-11-29, replacing the earlier "migrates to `allow`"). An
   existing "Cloud assistants on" becomes `cloud:* → * auto`; sessions and new token apps default to `auto`; #649's
   `full` becomes `allow` only for an app the user explicitly set to Full. Where `auto` can't hold: letters into a
   session's mailbox are delivered by default, and a bot whose agent can't be held to `auto`
   runs such requests as `ask`.
2. Cloud addresses are `x@cloud` and never carry a `.network`; a bare `@cloud` always means the cloud assistant. A
   computer may still be named `cloud`, and is then addressed `x@cloud.<network>` (lists show the full form). The
   computer name isn't reserved.
3. #649's `mcpMaxAccess` is dropped: the one table is the only place to look.
4. Cloud assistants may run routines and workflows only at `allow` with the matching scopes; off by default.
5. Clerk's `clientId` for a CIMD client is its metadata URL, the same for every user (checked with a real Claude CIMD
   sign-in; ChatGPT in A's dev e2e): keyed by `(account, clientId)`, a per-install id only adds an assistant to rename
   or forget.
6. Renaming and forgetting assistants from phones: yes.
7. Assistants' letters on disk for 30 days, 100 per computer: yes.
8. Bots and sessions here may always write to `x@cloud`: not a setting, no rule, no UI, no migration. The access
   table governs only what this computer can enforce as a receiver (owner, 2026-11-29).
