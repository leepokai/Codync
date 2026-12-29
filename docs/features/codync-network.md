# codync-network

The user's computers join private networks, and a bot on one messages a bot on another the way bots on one
computer already do ([bot collaboration](bot-collaboration.md)). A computer can be in several networks (`home`,
`work`), each kept apart ([several networks](#several-networks)). The network is the `codync-network` crate
(`host/crates/network`, its own [README](../../host/crates/network/README.md)): peer to peer over QUIC
([iroh](https://iroh.computer)), with no Codync server involved. Two computers agree on the hybrid post-quantum key
exchange `X25519MLKEM768` (a computer on a host from before 2.58.1 falls back to classical X25519 with it). It is off until the user creates or joins a network.
Why it is built this way, the options weighed and what comes next: [design](../design/codync-network.md).

## Set it up

On each computer, in the desktop app (the Network page, a section per computer it manages, this one first,
`NetworkView.tsx` / `NetworkSection.tsx`), the terminal UI (`N`, `host/src/tui/manage/network.rs`) or the CLI. These are the only
clients that change membership: the `network*` API methods are loopback-only, like pairing a device.

```sh
codync-host network create [name] [--network home] [--connector public|private|https://relay]  # this computer owns it
codync-host network invite [--network home]                                   # prints a one-time invite (1 h)
codync-host network join '<invite>' [name] [--network …] [--connector …]      # on the other computer
codync-host network                                                           # every network and who is around
codync-host network peers | promote <computer> | remove <computer> [--cascade] | recover <code> | leave
```

`--network` names the network (by name or id) and may be left out while the computer is in only one; for `create`
it is the new network's name (default `home`), for `join` it replaces the name the invite carries.

The apps show the recovery code once, in a sheet that only "I saved it" closes; the host keeps it nowhere and the
apps never fetch it again. An invite shows when it stops working (`networkInvite` → `expiresAt`). Each computer row
offers only what this computer may do to it: the host says so per row (`canRemove`, `canPromote`, from
`Role::removes` and `Role::promotes` in the crate) and for this computer (`canInvite` from `Role::invites`,
`canRecover`), so the apps never work out the role rules themselves. `own` marks the
user's own computers ([network keys](../reference/remote-relay/network-keys.md)).

The desktop app adds the computers it manages over SSH without a pasted invite: under each network where this
computer has `canInvite`, it lists every SSH computer whose own view has no network with the same `key`, and
**Add to the network** makes an invite here (`networkInvite`) and joins with it there (`networkJoin` through the
tunnel, the network's connector, the default name). Only the computer the app runs on adds; an SSH computer's
section never offers to add this one (the master → slave direction of Computers). A network both are in shows
once, in this computer's card, with one rules list per computer in it ("Who may message bots on …", each saved
on its own host); an SSH computer's own section lists only the networks this one isn't in, without Create or Join.
Once added, the bots on both computers may message each other (no rules = everyone in the network): adding a
computer is the permission.

The account's Codync Cloud computers are listed there too, with the same **Add to the network** button (they never
join on their own). A cloud computer takes `network*` calls only at itself, so the invite goes another way: this
computer's host (`networkInviteCloud`, loopback only) makes it, seals it with the network's connector to the cloud
computer's box key (`crypto::seal_invite`, bound to its computer id) and hands it to the Codync cloud
(`POST /v1/host/network-invites`), which takes it only from the user's own computers, can't read it and only gives it to
that computer in its `/v1/host/state` (`networkInvites`). The cloud computer opens it, joins (`remote::network_invites`), and says how it went
(`POST /v1/host/network-invites/{id}`); the invite is dropped then (or once it expires after an hour), so the button
works again. The invite is never logged. Whoever joins with it is known in the network as a [cloud
computer](remote-computers/cloud-computers.md).

The iPhone and Android apps read the network from the event stream's hello and through `networkView` (allowed for
paired devices over the encrypted channel): the computers with their roles, presence and offered bots, and whether
cloud assistants are on (`assistants`) and can reach the computer at all (`assistantsAvailable`: it's in a Codync
account), its coding agents' sessions (`sessions`) and the account's cloud assistant apps (`cloudAssistants`, which
phones may rename or forget through `renameAssistant` / `forgetAssistant`; none while the account's cloud can't be
reached). Never an invite or the recovery code. The **Network** row on the computer's card in Manage computers (and its long-press menu) opens it; it's
hidden when the host is older (no `network` in the hello) or the computer is in no network, has no cloud assistants
on that can reach it, no coding agents' sessions and no cloud assistant apps on the account.

**Live**: the node ticks a change hook (`Node::changes`, a `watch` channel) when members, roles, names, presence or
offered agents change; the host sends a `network` event (`{"type":"network","network": <networkView>}`) to every
client then and when cloud assistants are switched, and the stream's hello carries the view, so one sent before a
client subscribed isn't lost. Every client reads `networkView` when its network screen opens; that asks the other
computers in the background when what the host heard is over a minute old, so presence comes up to date through the
event. The first ask after the host starts is left to bot listings (`list_bots`), which wait up to 5 s for it.

`create` prints the **recovery code** once: the network's root key, kept on no computer. The connector picks the
fallback when two computers can't connect directly: iroh's public relays (`public`, the default), the user's own
`iroh-relay` (a URL), or none (`private`: same network, Tailscale or a VPN). Two computers keep one connection open
and use it both ways, so a computer whose firewall lets in only what it started (Windows by default) still gets
letters, with any connector ([design](../design/codync-network.md#how-two-computers-reach-each-other)). A computer that moves to another network signs
where it is again and tells the others, so it stays reachable without a restart. A computer's name defaults to its host
name; a taken name gets a number (`laptop-2`), also when two admins admit the same name before their copies meet
(the later admission gets the number, on every copy). No computer's name changes when another is removed. A
removed one's name counts as taken (`laptop` rejoins as `laptop-2`): [names](../design/codync-network.md#addresses).

## Several networks

Each network this computer is in has its **own node**: its own key, roster, connector and rules, in its own folder
of the data directory (`network` for the first, `network-<id>` after), listed in kv `networks`
(`host/src/network/saved.rs`). One node per network, rather than one node with several rosters, keeps networks
apart: members of one can't tell the computer is in another (different keys), a stolen key or a bad roster in one
reaches no other, connectors differ per network (a private home network, a work one on relays), and nothing on the
wire changed. The cost is one endpoint per network.

- The view (`networkView`, the `network` event, the hello) lists `networks`, the first being the default, each with
  its `id` (local to this computer), `key` (the network's own id, its root key: the same on every computer in it),
  `name`, this computer's name and role there, `canInvite`/`canRecover`, `connector`, `computers` and
  `rules`. Methods take `network` (`networkInvite`, `networkRemove`, `setNetworkRules`, …); `networkLeave` stops
  this computer's node for one and deletes its folder (the others list the computer until they remove it).
- An invite carries the network's name (`Node::set_network_name`, read with `codync_network::read_invite`), so a
  computer that joins calls it the same; a name already used here gets a number (`home-2`). Joining a network this
  computer is already in is refused.
- **Addresses** name the network when they need to: `reviewer@desk.home`. While the computer is in several,
  `list_bots` ids carry the network (`computer` reads `desk.home`, and the `computer` filter `desk` finds it); a
  bare name or `name@computer` is taken where exactly one network has it, and two candidates are refused with both
  full addresses. With one network, ids stay `reviewer@desk`.
- This computer's bots are offered in every network under the same address name; the per-bot offered switch applies
  to all of them. Each network's letters come in through its own node and their answers go back through it.
- A computer that was in one network before keeps it, under the name `home` (its folder and its old kv connector
  and rules are taken over once).

## Who may do what

The roster is a log of signed changes every member keeps a copy of; copies merge, and every computer works out the
same members whatever order the entries arrived in.

| Role | Can |
|---|---|
| Root key (recovery code) | name the owner (move it to another computer) |
| Owner (the computer that created the network) | invite, remove anyone, promote admins |
| Admin | invite, remove plain members |
| Member | message, list, block on itself |

A removed computer stays removed; it rejoins only with a new key. `--cascade` also voids every computer it
admitted (a stolen one). Every computer compares rosters with the others when it starts and every 6 hours, so one
that was off learns of a removal.

- **Recovery wins.** Only the root removes the current owner, and an owner that a later owner (or the root)
  removed with `--cascade` removes and promotes no one, whatever time it signs with: a stolen owner can't undo its
  replacement with backdated entries.
- **The log stays small.** Every copy keeps only entries that can count: none by a computer the log never let in,
  no admissions, promotions or removals by plain members, each computer's newest location only (none for a removed
  one), and at most 256 entries per computer, each within bounds (a name a computer could have, at most 64
  addresses, 8 KiB in all). So the whole roster always fits in the one frame (1 MiB) a hello carries it in.

## Bots across computers

- Every visible bot is offered under its **address name** (`Code Reviewer` → `code-reviewer`, a second
  `reviewer` → `reviewer-2`); from another computer it is `code-reviewer@desk`. The host keeps every name it ever
  gave out (kv `network_handles`), so a name never moves to another bot: a letter on its way to a renamed or
  deleted bot can't reach the wrong one. What the network offers is published after each bot is created, changed
  or deleted.
- `list_bots` lists this computer's bots, then the other computers' (ids `name@computer`, `status` online/away),
  filtered by `query`, `computer`, `online` and `kind`, and paged by `limit` (default 20, at most 50) and `cursor`.
  Every row says its `kind`: `codync` (a Codync bot), a coding agent's session ([which agents](#which-agents-work)),
  `terminal`, or `other` (an agent it doesn't recognize, or a computer from before kinds). Each computer states the
  kind in what it offers (`codync_network::AgentKind` on the wire `Agent`; `gemini` and `amp` are in the list, but
  nothing in Codync reports them yet; a computer that doesn't know a kind reads `other`); for the sessions the network
  knocks on, the crate takes it from their `Reach`, and the network view's `agents` carry it too. A listing
  past the limit adds `summary` (bots per computer). What other computers offer is cached for a minute and refreshed
  in the background; the first listing waits up to 5 s for it. Each hello numbers its
  offer (`edition`: the node's start and a count), so of two that cross on the way the older one never undoes the
  newer; one without a number (an older version) is taken as it comes.
- `send_message` takes `to: "bot:<id>"`: a bot id, an address name, or `name@computer` (an outside agent's reaches a thread as well, `thread:<taskId>`: [outside parties and threads](conversations.md#an-outside-party-and-a-thread); never the user or a coordinator; `message_bot` until 2.65.0, [the rename](../reference/compatibility.md#outside-agents-tools)). A request to another computer is a letter; the
  recipient computer turns it into a bot request in that bot's conversation with the sender
  ([two bots' conversations](groups-and-replies.md#two-bots-conversations)), and its outcome goes back as a letter that
  names the request (`reply_to`, `meta.codync` = `completed`, `failed` or `cancelled`). The request ends there and the
  sender gets the usual reply turn.
  A request for a bot that went away after its computer took the letter comes back `failed`. An answer may come
  from a bot the computer no longer offers (renamed or deleted while it worked).
- Each computer keeps its own conversation: its bot is the only member, and the bot on the other computer is
  `conversation.peer {id, name}` ("Reviewer on desk"), since its id isn't in this computer's bot list. What the user
  writes there only this computer's bot reads.
- Other computers' bots stay out of the apps' bot lists: a phone chats with a computer's own bots, and a bot
  elsewhere is reached by asking a local one. The network screens list them under their computer.
- A computer that wakes from sleep drops the connections it kept (the others gave them up meanwhile) and opens new
  ones within seconds, so letters don't wait on a dead one.
- A letter to a computer that is away waits in the sender's outbox for up to a day, and so does one for a computer
  that has started but not offered its bots yet (it answers *later*; offering them calls everyone back). Letters
  reach a computer in the order they were sent: a new one goes after those still waiting for it. One from a held turn waits only behind others from held turns and
  holds up no free one, since a computer on an older version takes none of them until it updates. Stop on a request
  whose letter still waits takes the letter back, so the other computer never starts work nobody waits for; only a
  letter already on its way at that moment, as that computer answers again, may still arrive, and its answer then
  shows in the chat as a note (`network_failed` `taken_back_answered`). A reply
  reaches its request even when the asking bot was renamed or hidden meanwhile. The chain's hop count travels
  across computers (replies carry it back, one more handoff each), never capped by the network: the bot a chain
  reaches holds its own **Limit conversation rounds** (off by default, `team::limit::rounds` in `remote::requested`,
  [usage brakes](usage-limits.md#usage-brakes)), and refuses a letter past it with the reason. The receiving computer
  enforces its own budgets: a burst of 5 messages per pair of agents then one every 2 minutes, 100 per computer then
  one every 15 seconds (the rest wait there and the sending bot is told why; the answer that ends a request goes past
  them), the same words twice in 10 minutes refused. (Before 2.65.0 the network also stopped a chain after 8 handoffs, `guard::MAX_HOPS`; an older
  computer keeps doing so until it updates.) A letter's id is at most 64 bytes, its addresses 256 (40 characters of any script), its body 64 KiB; what another computer
  offers is kept to its first 200 agents, names cut to 80 bytes and descriptions to 1 KiB. A letter that isn't a
  request (a notice, or a reply nobody waits for after a restart) shows as a "Note from …" notice in the bot's chat.
- Coding agents' sessions on this computer that aren't Codync bots get a Network address and a mailbox from
  `codync-host mcp network` (stdio MCP, local API `agentCall`, loopback only; [sessions](#coding-agents-sessions)).
  They get the cloud assistant's tools (`chat/team/assistant.rs`) under their address (a conversation with "api-claude (this
  computer)"), with their own replies and no cloud switch or per-bot cloud scope; letters elsewhere are sent as
  `<address>@<computer>`. They also get `whoami`, `set_name` and `check_inbox` (`chat/team/mailbox.rs`), and the
  thread, routine and workflow tools of [MCP access](mcp-access.md), at the computer's level for sessions here.
  Started with an app's token (`--token`, `CODYNC_MCP_TOKEN`), every tool, the messaging and mailbox ones too, runs
  as that app, on its `app:<id>` rows and its bots ([MCP access](mcp-access.md#levels)). Added by `codync-host network setup` (below).
- Agents that aren't Codync bots use the same letters: the standalone `codync-network` daemon offers Claude Code
  sessions (their inbox socket) and Codex threads (`codex queue`), see the crate README. It keeps its own key in
  `~/.codync-network` (the host's are `~/.codync/network` and `network-…`, one per network), so beside a host it is a computer of its own.

## Coding agents' sessions

### Which agents work

Every one of them can list bots and sessions, send with `send_message` and read its mail with `check_inbox`. They
differ in how soon a session hears of new mail and whether it keeps its address. "Tried" is what was run with the
real agent ([evidence](../plans/agent-sessions.md)); the host's own tests (`host/tests/network_e2e.rs`) imitate the
agents' calls and hooks.

| Agent (`kind`) | `network setup` adds | Hears of new mail (macOS, Linux) | Address | Tried with the real agent |
|---|---|---|---|---|
| Claude Code (`claude-code`) | MCP server (`claude mcp add`) | **push**: an idle session starts a turn | kept; title and working/idle shown | session id; push in an interactive session (mocked model) |
| Codex (`codex`) | MCP server and hooks (approve once in `/hooks`) | **turn**: after a tool call or when a turn ends | kept; title shown | session id and hooks (mocked model) |
| Copilot CLI (`copilot`) | MCP server and hooks | **turn** | kept | session id and hooks (mocked model) |
| Grok (`grok`) | MCP server and hooks | **turn** | kept | session id and hooks (mocked model) |
| Antigravity (`antigravity`) | MCP server (`agy mcp add`) | **pull**: when it calls `check_inbox` | kept | session id only; hooks and reading mail not tried |
| pi (`pi`) | MCP server (`pi mcp add`) | **pull** | temporary | that it sends no session id; reading mail not tried |
| Cursor (`cursor`) | `~/.cursor/mcp.json` | **pull** | temporary | that it sends no session id; reading mail not tried |
| opencode (`opencode`) | its `opencode.json(c)` | **pull** | temporary (1.19.5 sends no session id) | the MCP handshake only, never a tool call |
| Any other MCP client, Gemini CLI and Amp included (`other`) | nothing: add `codync-host mcp network` as a stdio server by hand | **pull** | temporary | not tried |

On Windows every agent is **pull**: hooks and push aren't set up there. A temporary address lasts while the agent's
MCP server runs; the Network page leaves it out, and it can't be offered to other computers.

### How a session is known

`codync-host mcp network` keys each caller by its session id (`host/src/network/sessions.rs`), from
`codync_network::sessions`:

- **Kind** from the MCP client's name (`AgentKind::of_mcp_client`), never from the environment alone:
  an agent started from a Claude Code shell inherits that session's `CLAUDE_CODE_SESSION_ID`. The name is
  `initialize`'s `clientInfo.name`, or, from a stateless client (MCP 2026-07-28, Claude Code from 2.1.353), which never
  sends `initialize`, each request's `_meta["io.modelcontextprotocol/clientInfo"].name` (`mcp::client_name`). The first
  one given counts; a client that names itself nowhere is `other`, and isn't woken.
- **Session id**: Claude Code from the session its inbox socket is in now (`~/.claude/sessions/<pid>.json`, so a
  `/clear` moves it), else `CLAUDE_CODE_SESSION_ID`; Copilot CLI from `COPILOT_AGENT_SESSION_ID`; Grok (`grok-shell-<server>`) from `GROK_SESSION_ID`; Codex
  (`sessionId`) and Antigravity (root conversation id) from each tool call's `_meta`; opencode from
  `ai.opencode/sessionID` when it sends one. No id (pi, Cursor, any other MCP client): the MCP server's process keys
  it, the session is `temporary` (no title in listings, forgotten a day after its last call).
- **Address**, chosen at the first call that knows the session: `<git root or folder>-<agent>` (`api-claude`), numbered on a clash (`-2`). It is
  reserved in the bots' address book (kv `network_handles`, owner `session:<key>`), so no bot or session ever takes
  it, also after `set_name` retires it. The same session id gets the same address and its waiting mail; the agent's
  title never changes it. A session unseen for 30 days with no mail waiting is forgotten (its address stays
  reserved), so coming back after that gives it a new address. Under whichever address it goes by, it is the same
  party: the [rules](#access-rules) that name it and the threads it started stay its own (`network/addresses.rs`, the
  address book read back: whom an address was given to and what they go by now).
- **Title and busy/idle**: read from the agent's own files, off the async workers (Claude Code's session registry,
  Codex's `session_index.jsonl`): the title on each of the session's calls, cached with it; busy/idle each time
  another session lists it, never stored. Display only.
- **Mailbox** (kv `network_mail`, by session key, 100 letters per session): `send_message` to a session's address leaves a letter;
  `check_inbox` (`waitSecs` up to 50) returns them, each in a `<letter>` tag closed only by its random nonce ([prompt format](../architecture/prompt-format.md)), with a note that they aren't the
  user's words, with a `cursor`; they stay until the session's MCP server, once it wrote the result, acknowledges the
  read (`ack_inbox`, `network/sessions/inbox.rs`). A read never acknowledged (the agent was gone) comes back once,
  marked `again`, and goes a day later. Bots' replies to the session's own requests are letters too (`status`,
  `replyTo` = the request); `read_replies` is a deprecated alias. A session may also write to the account's cloud
  assistants (`chatgpt@cloud`, [mailboxes](cloud-assistants.md#mailboxes)), whose answers come to its inbox. Every tool result carries `you` (the address) and, with mail waiting,
  `unread` (a count, never text). The tier is `pull`, `turn` once its agent runs our hook, or `push` once its MCP server waits (below); it only rises.
- **Turn tier** (`codync-host network hook <codex|copilot|grok>`, local API `networkHook`, loopback only): the
  agent's `PostToolUse` and `Stop` hooks run it with the hook's JSON on stdin (`hook_event_name`, `session_id`,
  the same id its MCP server gives). It tells the session how many letters wait (a count, never their text) and, once it printed that,
  confirms with a second call (`told`: the newest letter's id, kept as `announced` unless a newer one is; a `Stop`
  prints its block only once confirmed, so a host that can't save it lets the turn end), so a hook that runs at every
  step doesn't repeat it and a `Stop` that keeps the turn going (`decision: block`) can't loop, while a notice the
  hook never got (a timeout) is told again; a hook also counts as the session being seen (saved once a day); the agent reads them with
  `check_inbox` as before. It never registers a session (only its MCP server does) and prints nothing when the host
  is down, the event isn't one of those two, or `CODYNC_BOT` is set; it waits at most 2 s for its stdin and the answer, and 2 s for the confirmation. The first hook raises the
  session's tier to `turn`. What each agent reads back is `codync_network::hooks` (Codex and Grok:
  `hookSpecificOutput.additionalContext`, Codex refusing any other field; Copilot CLI: top-level
  `additionalContext`). Checked end to end with each agent's CLI on aimock. 
- **Setup** (`codync-host network setup [agent…] [--remove]`, `network_cli/setup.rs`): with no agent named, every
  one installed here (Claude Code, Codex, Copilot CLI, Grok, pi, Antigravity, Cursor, opencode). The MCP server goes in
  as `codync` = this binary's own path (Homebrew's `bin` link rather than its versioned keg) + `mcp network` (`--port` when not the default), through the agent's own
  `mcp add` (user scope), or into its file where it has none (Cursor `~/.cursor/mcp.json`, opencode
  `opencode.jsonc` or `opencode.json` in its config folder, edited only while it parses as plain JSON). Hooks (macOS and Linux): Copilot CLI and Grok get a
  file of our own (`~/.copilot/hooks/codync.json`, `~/.grok/hooks/codync.json`); Codex's shared `hooks.json` gets
  one group per event appended last, an older one of ours replaced in place, since Codex trusts each hook by its
  place (approve them once in `/hooks`). The agent's config is read first: a `codync` entry that isn't a
  `codync-host … mcp network` server is left alone and reported, one of ours at another path or with other
  arguments is replaced (also a Claude Code project's own, local-scope one, which wins over the user's: removed with
  `claude mcp remove -s local` in that folder), a file that doesn't parse is never written. Each agent's config folder
  follows its variable (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `COPILOT_HOME`, `GROK_HOME`, `PI_CODING_AGENT_DIR`,
  `XDG_CONFIG_HOME`); a file reached through a link is written at its target with its mode kept. A host on another data folder (`CODYNC_HOME`, a sandbox) isn't reached: the agents start the server without that variable, and setup says so. Running it again changes nothing; `--remove`
  takes out only ours. Works without the host; each agent's outcome is counted through `track` when it runs
  (`network_setup`, with the failure's category). A server added by hand with the old `--name` flag no longer starts;
  running setup replaces it.
- **Other computers**: a session is offered to a network only when one of its rules is an `allow` naming the
  session's address (`rules::opens`; `*` doesn't count), as `Reach::Mailbox`. Its letters, too, pass only a rule
  that names it (`rules::mailbox_access`: a `*` allow doesn't open it, while a `*` deny or ceiling still applies;
  no rule, denied), and a ceiling (`auto`, `ask`) refuses them: a session can't be held to one. A letter lands in the
  mailbox under its own id, from its sender's address (with the network while this computer is in several). The
  session answers with `send_message` and `replyTo` = that id: an answer letter (`meta` completed) that ends the
  sender's request, which that computer takes since it asked; `send_message` says `delivered`, or `queued` when the
  other computer is away or slow. A session may never answer, so a request to one (an agent that computer doesn't
  offer as a Codync bot) doesn't hold one of the asker's 16 slots for requests waiting to start. A request to one, or to another computer, stops waiting after a week, as failed. An answer to a session's own request
  always gets in.
- **Bots**: a bot's `list_bots` lists the sessions here too, and its `send_message` to a session's address leaves a
  letter under the request's id, from the bot's id, which no rename or restart changes (`remote::to_mailbox`); the request
  waits in the bot's conversation with that session. When the session answers with `replyTo` = that id, the answer ends it and comes back
  as from another computer: read at the session's row (`auto` by default), carrying the chain's hops. Only the session it went to can end it, and only with the asking bot as `botId`. A letter a full inbox
  (100) drops unread ends its request as failed. A bot's id or address name wins over a session's saved address that
  happens to equal it (such a session isn't listed to bots). The
  request is checked like any other (the bot's turn, the usage brake) but holds no slot. A bot's request to a
  session on another computer goes as a letter like any other, and the session's answer comes back the same way.
  The question is kept, so an answer finds it after a host restart too.
- **Push tier** (Claude Code on macOS and Linux): the session's own `codync-host mcp network` (`mcp::push`) waits on
  `networkHook` (`push`, `waitSecs` up to 50, woken by `arrived`) and, once the session is idle (its registry's
  `status`), asks again (the session may have read its mail meanwhile) and writes the same count-only notice, marked as an automated notice and not the user's words, to the
  inbox socket and token Claude Code gives its own children (`codync_network::post_to_own_claude_session`): an idle
  session starts a turn on it. A message written mid-turn didn't reach the turn in testing, so it waits for idle.
  Claude Code itself frames it as from "another Claude session" with its own rules against escalation. Confirmed
  (`told`, `push`) only once written. With the computer's **Limit session wake-ups** on (the Network page's Limits card, `sessionWakes`, off by default,
  12 an hour unless moved: [usage brakes](usage-limits.md#usage-brakes)), a session is woken at most that many times
  an hour, so two sessions answering each other can't keep each other working unattended; a wake counts once confirmed, and past that the session isn't woken
  again until the hour's count frees up, or it reads them with `check_inbox` itself (`wake_limited` once per held letter). Never for a bot's agent (`CODYNC_BOT`). Its tier is `push` from its first wait; a tier only rises.
- A Codync bot's agent runs with `CODYNC_BOT` set, so a user-scope `codync` server it loads refuses its calls
  (the bot has its team tools).
- PostHog: `network_session` with `action` (`registered`, `renamed`, `posted`, `read`, `answered`, `asked`, `ask_failed`, `expired`, `dropped`, `hooked`, `told`, `pushes`, `pushed`, `wake_limited`, `push_failed`) and `kind`, with `named` on `registered` (whether the client named itself) ([catalog](../reference/analytics-events.md)).
- **In the apps** (`networkView`'s `sessions`, `Sessions::listed`): the sessions not temporary and seen in the last
  week or named by a rule, each with its address, title, kind and logo (`registry`), tier, last call (`seen`) and
  `state`: `working`/`idle` where its agent says (Claude Code's registry, unless the process it names is gone),
  else `online`/`offline` by whether its MCP server's process (pid and start time, `Caller::running`) still runs;
  none on Windows. The host sends them in order, running first (`runs`), then the most recent, and marks `older`
  the ones neither running nor called in the last day. The state is kept in memory for the listed sessions only,
  read again off the async workers when `networkView` is asked and every 10 s while the host runs
  (`api::follow_live`, so a page left open follows its sessions), and a change is a
  `network` event; so is a new session, a new title or a rename. Every client shows them on its Network page
  (desktop `SessionsCard`, for its own computer only; iPhone and Android `NetworkSheet`, for the computer open;
  TUI network sheet): the older ones fold under "Older sessions: N" (the TUI lists them dimmed after the others as
  far as room allows, then "More sessions: N"). A dot shows running; words only for working and idle. The rule
  pickers (desktop, TUI) offer this computer's sessions as targets, with the levels the host sends with each
  (`levels`: Allow and Deny, `sessions::LEVELS`); `setNetworkRules` saves any other level on a session as Deny
  (an older rule, or one from the API), so the rest of the list still saves and nothing gets more access. Each session's
  `tier` is its saved `tier`; every client labels `pull`, `turn` and `push`.
- Not yet: the turn tier for Cursor (its MCP calls carry no session id), Gemini CLI and Antigravity; the push tier for pi and opencode (their MCP calls carry no session id: opencode 1.19.5 sends no `_meta` id), Codex (`codex queue` unverified on an idle thread) and Claude Code on Windows: [plan](../plans/agent-sessions.md).

## Who reaches this computer's bots

Every check is the **receiving** computer's, like the message budgets: no rule depends on the sender's goodwill,
and nothing new crosses the wire beyond a refusal's reason.

- **Offered to the network**, per bot (`offeredToNetwork` on the bot, on by default): a bot that's off isn't
  published (`network::publish` filters it), so other computers don't list it, and a letter to it is refused like
  one to an unknown agent. It still messages bots elsewhere and hears back (the node sends as it without offering
  it, `Node::set_senders`). It's a bot setting, so any paired device may change it.
- **Reachable by cloud assistants**, per bot: a view of the bot's one row in the [access rules](#access-rules)
  (`cloud:* → <bot> deny`), which every client's bot editor shows and any paired device may add or remove. Off wins
  over any row naming one assistant (`access::on_bot_in`). A letter
  from a cloud assistant through another computer (`cloud-assistant@desk`, with `meta.cloud`) meets this computer's
  own cloud rows (`remote::take`).
- **Rules**, per network: an ordered list of `{fromComputer, fromAgent, toAgent, access}` (`allow`, `auto`, `ask`
  or `deny`, `*` for any). The first rule that matches decides; a sender no rule matches gets the node's default
  (`Node::set_default_access`, `allow` in the crate). A Codync host sets `auto` (`network::DEFAULT_ACCESS`), and
  `networkView` shows it as each network's `defaultAccess`. A network saved before that default (kv `networks`
  without `autoDefault`) keeps the computers already in it at `allow`, once, at the host's next start: an
  `allow *@<computer> → *` rule after the user's own for each that has no whole-computer rule (`saved::kept_members`)
  (`codync_network::rules`). The crate checks them in `node/inbound.rs` before it takes a letter, so the standalone
  daemon has them too (`rules.json` beside `agents.json`,
  `codync-network rules allow|auto|ask|deny <agent@computer> <agent> [--first]`, `rules remove <n>`).
- **`auto` and `ask` are ceilings** on how a bot works on that sender's text, never a way to work more freely than
  the bot is set ([ceilings](#ceilings-auto-and-ask)). An app older than the level shows such a rule as Deny,
  never wider than it is.
  A refused letter's sender gets the reason as its tool error, for example "desk refused it: reviewer doesn't take
  messages from lead@laptop", and its request ends failed. An answer to one of this computer's own
  requests passes (the crate keeps each request's id, the computer it went to and the agent that sent it), so a
  rule added while a request runs doesn't strand it: only from that computer, only to that agent, and only until
  the answer that says how it ended (`meta`). Each network's rules are its rows of the [access rules](#access-rules),
  which its node gets when it starts and after every change (`Node::set_rules`, so the crate is unchanged);
  `networkView` shows them as each network's `rules` too, so older apps list them.
- The master switches stay at the computer: being in a network, and the access rules.

## Access rules

One table per computer says who may do what here (kv `access_rules`, `host/src/access.rs`; [plan](../plans/cloud-assistant-addresses.md) §3):
rows `{from, to, access}`, the first that matches deciding, within a kind rows naming one sender or agent before `*`
(another computer's rows keep the user's order).

| `from` | Who | Default (no row) | Levels |
|---|---|---|---|
| `cloud:*`, `cloud:<clientId>` | a cloud assistant app (shown as its address) | `deny`; turning cloud assistants on adds `cloud:* → * auto` | all five |
| `session:*`, `session:<address>` | a coding agent's session on this computer | `auto` | all five |
| `app:<id>` | an outside app with a token ([MCP access](mcp-access.md)) | what `app:*` says | all five |
| `app:*` | any app without a row of its own | `auto` | all five |
| `<agent>@<computer>`, `*` (with `network`) | an agent on another computer in that network | the network's (`auto`) | `deny`, `ask`, `auto`, `allow`; to a session's mailbox `deny` or delivered (`allow`) |

- **The defaults are rows too**: `cloud:* → *`, `session:* → *`, `app:* → *` and `app:* → app:*` are always listed,
  last in their group, with the built-in level as `defaultLevel`, and can be changed and put back. An app with a row of
  its own (`app:<id> → *`) keeps it when Any app changes; deleting that row makes it follow again. What a network's
  computers get without a row is that network's `defaultAccess` (kv `networks`), set with `setNetworkRules`. A session's
  mailbox doesn't follow it: only a rule naming the mailbox opens it.
- **This computer's own row** (kv `access_local`, `allow` without one) is how far messages between its own bots and
  threads go: `send_message` to threads, coordinators and bots, answers included, when both sides are the user's own (an
  app's thread goes by its app's rows). The turn that handles one runs at `min(row, the recipient's own mode)`; `read`
  and `deny` refuse when sent. It holds that turn alone: its reports and answers don't carry it on (`Hold::row`,
  [message levels](../architecture/permissions.md#message-levels)). It doesn't cover what the user writes, work a chat
  hands to its threads or tells them, a thread's report, the answer to a thread's question, or group chats.
- **What can't be read is `deny`**: an unreadable table, address book, network default or own row never lets anyone in
  further than the user set. A change on top of a table the database can't read is refused; on one it can't understand, it starts
  from `deny` for everyone, as shown.
- **Between two apps**: a row `app:X → app:Y` says how far X's messages go in the threads Y started on this computer's
  bots (`access::between_apps`), one direction each. A pair without one goes by `app:* → app:*`, `allow` unless
  changed, and one app's own threads are never a pair. At `allow` they go through: the turn that handles one runs at
  the lower of X's level and Y's thread's own ([message levels](../architecture/permissions.md#message-levels)). A row
  only makes that stricter, and `read` or `deny` closes the direction: X's threads' `send_message` to siblings (analytics
  `thread_messaged` `app_rule`), their answers to Y's, and X's own `send_message` to them, `thread_steer`, `thread_interrupt`
  and answers to cards there. Each side
  names one app, never the same one, or both are `app:*`. `*` as `to` still means any bot, and never an app.
- `to` is a bot's id or address, a session's address, another app (above), or `*`. Writing *to* a cloud assistant (`x@cloud`) is always
  allowed, no row (its mailbox is read from the cloud).
- **A row stays with whom it was made for.** An address in one stands for the session or bot it was given to: the table
  is read with the address they go by now (`access::follow`), after a session's `set_name`, its return once it was
  forgotten, or a bot's rename (a hidden bot keeps its own), and the apps show that one. Where two rows made for one
  agent under different addresses can match the same request (`Row::meets`), the looser stays behind with an earlier
  address: another address never frees an agent from a rule. `network::publish` changes each network's node's rules
  together with what it offers.
  `set_name` never gives a session an address a row names already: it is numbered, as on a clash.
- **One scale**, `deny < read < ask < auto < allow`, the same on every path: `read` lists and reads (`list_bots`,
  `thread_list`, `thread_read`, `thread_wait`, `worker_capabilities`, its own mailbox) and sends nothing;
  `send_message` runs the bot's turn under the row as a [ceiling](#ceilings-auto-and-ask) (`allow`: as the bot is
  set); the worker tools act at it; routines and workflows need `allow` and the app's scopes. A bot whose agent
  has no mode for `auto` works on such a request in its asking mode (every request it makes a card), or, with none,
  doesn't take it.
  No default and no migration is `allow` for anything that can be held to a ceiling.
- **A cloud letter through another computer** keeps `cloud-assistant@<computer>` as its sender, so older computers
  apply their switch, and adds `meta.cloud: {client, address}`; this computer holds it to the stricter of its
  `cloud:` rows for that client (only `cloud:*` for a letter without `meta.cloud`) and its row for the sending
  computer.
- **Account invariants**: `cloud:` rows apply only while this computer is in the Codync account
  (`assistantsAvailable`); `setAccessRules` refuses one above `deny` otherwise, and a state pull with no owner
  removes every cloud row above `deny` (`access::reset_cloud`), so the next account is asked again.
- **API**: `networkView` carries `accessRules`, groups in order (`cloud`, `session`, `app`, then one `computer` group
  per network with its `network`, `name` and `defaultAccess`), each with the `levels` a new row can take and its
  `rows`, each row with its own `levels`, `label` (`chatgpt@cloud`, an app's name) and `toLabel` (a bot's name) and
  `default` (a default row at its built-in level, `Row::default_level`: no rule of the user's). The app group also has
  a row per app, `inherited: true` where the app has none of its own: the host filled it in and never saves it back
  unless its level was changed (`access::filled_in`). Last comes `{kind: "local", access, defaultLevel, levels,
  detail, rows: []}`, this computer's own row. A row between two apps has `toKind: "app"` and the other app's name as
  `toLabel`, and the app group lists the apps a new one can name (`targets: [{id: "app:<id>", label}]`). A client from
  before them shows such a row by its names and saves it back as it was. Revoking an app removes its rows on either
  side. `setAccessRules {rows?, local?}` replaces the whole table, or sets this computer's own row; what is left out
  stays (loopback only: the desktop app and the terminal UI, never a phone, an outside app or a bot). It leaves alone
  the rows of a network whose node didn't start, which the apps don't see and which stay; a row naming a bot by its
  address is saved under the bot's id, and a row to a session's mailbox at a ceiling as `deny`
  (`access::api::to_mailbox`, shared with `setNetworkRules`). `setNetworkRules {network, rules?, defaultAccess?}`
  replaces one network's rows, sets its default, or both. Every change to the table (the bot switch, an app's level or
  revoke, a deleted bot) ends in `access::api::applied`: the nodes' rules, the cloud status's `assistants`, and a
  `network` event, so every open client reads the table again. Phones show the table read-only on the Network page.
- **Older apps**: the host still sends `assistants` (any cloud row above `deny`), each bot's `reachableByAssistants`
  and each network's `rules`, and takes `setAssistants`: off puts the
  cloud rows aside (kv `access_rules_aside`, `access/switches.rs`) and leaves `cloud:* → * deny`; on brings them
  back, or adds `cloud:* → * auto` when none let anyone in. Leaving the account, or moving to another, drops what
  waits aside too. An older app shows `read` as Deny.
- **Migration**, once at the first start of a host with the table (kv `access_migrated`, `access::migrate`), a cap
  never a raise: Cloud assistants on → `cloud:* → * auto`; a bot with Reachable by cloud assistants off →
  `cloud:* → <bot> deny`; `mcpLocalAccess` under the maximum, when below Auto → `session:* → *` at it; each app →
  `app:<id> → *` at its level under the maximum (`allow` only where the user set both to Full); each network's rules
  as they are. The old keys stay until the cleanup phase.
- Clients: the cloud, session and app rows in one card, **Who may do what here**, each network's rows in its own
  card. Desktop Network page (`AccessRulesCard`, `AccessRuleSheet`: level, From, To bot); terminal UI MCP access sheet
  (cloud and session rows: ←/→ level, `a` adds one with the same three fields, `x` deletes one) and network sheet
  (each network's rows, saved with `setNetworkRules`); both also list and change the defaults (the desktop's restore button, `d` in the terminal UI); iPhone and Android `NetworkSheet` (read-only, the defaults too), whose Network
  page also shows when the table holds a rule of the user's (any row but one the host marks `default`), or this computer's own row was changed. An app has
  one level on the clients (its row to any bot); a row for an app on one bot comes only from the API, and the desktop
  card deletes it.
- **The defaults on the clients** come after the user's rules, marked **Default**, or **Default: …** with the level they
  come with once changed (`defaultLevel`); the desktop's restore button and `d` in the terminal UI put one back by
  saving that level. `inherited` rows are neither listed nor sent back, and the app → app default shows only with two
  apps (or once changed), its `allow` as **As the sending app**. A host without `defaultLevel` keeps the older screen,
  where the network's footer says its `defaultAccess`.
- Analytics: `access_migrated` once and `access_rules_changed` on every change, rows by kind and level
  (`cloud_auto`, …), this computer's own row (`local`) and the networks' defaults (`network_default_<level>`), never
  whom they name.
- Verification: `host/src/access/tests.rs` (lookup, order, the older switch, a table saved as shown, the migration
  matrix, the default rows, unreadable settings), `host/tests/local_rule_e2e.rs` (this computer's own row at each
  level, and over a restart), `host/tests/network_e2e.rs` (a network's default set, kept and put back, each network's
  rows, a bot's cloud switch, an agent held to Auto working as Ask), `apps/desktop/e2e/access-rules.spec.ts` (the
  groups, a level change, a rule added and deleted, a rule between two apps, a default changed and put back),
  `apps/desktop/e2e/network-rules.spec.ts` (a network's default), `apps/maestro/access-rules.yaml` (the phones' card,
  read-only, for changed defaults alone).

### Ceilings: `auto` and `ask`

A letter that came in under a ceiling carries it (`Message::access`). It is a message of the bot's
[conversation](conversations.md) with the sender, and the bot answers it from its **side session** there: a
fork of its chat (at every level, the user's decision: the shared prefix keeps the prompt cache warm, and a less-trusted
computer may hear of the chat). **Every turn of that side session is held** to the level this computer's rules give
the sender, read again at each turn (`team::conversation::level`, `Actor::side_hold`): requests, answers, the user's own
words there and the turns its agent starts by itself after background work alike. A rule raised or lowered applies from
the side session's next turn; the rule's level is never stored, so a restart reads the rules again. A rule that can't
be read (a network left, a row an older host kept without the sender's name) holds as `ask`, and so does `deny` for an
answer that gets past it. The bot's private chat is never held: an answer below `allow` to what the chat asked goes to
the bot's side session in that conversation (`rounds::ask`), never into the chat: the chat gets what that session hands
on, or, when it hands on nothing, the answer framed as a conclusion. The line the chat gets about
a held request doesn't quote it. A held side session may message this computer's bots and threads: the
[round](conversations.md#the-one-rule) its words join or open is held to its level, so they never reach a freer session.
A letter to another computer carries the level too (`Letter::level`, `ceilings.carried`): the receiving computer holds
the round the letter joins to it (`Message::level`, `remote::requested`), so its side session is held to the stricter of
its own rule for the sender and the level the letter carries, which can only make it stricter. Such a letter goes as its own request
(`deliverHeld`, codync-network 0.6), which one from before 2.65.0 can't read: it waits in the outbox, as for one that is
away, until that one updates, never unheld. [An answer](../architecture/permissions/answers-between-computers.md)
carries only others' levels, or says why none comes. Nothing can
hold a coding agent's session or a cloud assistant: a held turn's message to one is refused, unless it is held by [that
agent's own words](../architecture/permissions/agents-nothing-can-hold.md).
When the round is over, what the side session handed on wakes the chat at the chat's own mode, marked as the sender's
words ([conclusions](conversations.md#conclusions)).

| | `allow` | `auto` | `ask` |
|---|---|---|---|
| Agent mode | the bot's | the bot's when it is no freer than the agent's Auto mode, otherwise that | the bot's when it is no freer than Manual, otherwise the agent's asking mode (read-only on an agent with none, such as Codex) |
| Permission requests that reach Codync | a card, unless the bot's mode is `approveAll` | always a card | always a card |
| Requests after the turn (a background subagent), until the next thing in the bot's queue | approved under `approveAll`, else declined | declined | declined |

- The mode comes from the agent's own list by how freely each lets it act (`agent::modes::Modes::under`, the ranks
  agent fallbacks use), never freer than the bot works without the ceiling: a bot set to Auto on an agent without
  an Auto mode keeps the mode its session is in, and a fallback step without the bot's mode stays within its
  stand-in. The bot's own mode comes back before its next turn.
- An agent with no mode that can be ranked under `auto` works on it in the mode it has for `ask`,
  never in the one it's in (Goose's `auto` approves every tool call by itself); one that lists no modes, or none that
  low, doesn't take the turn: how freely it works can't be told. The request ends failed with the reason, and `network_failed` reports stage `ceiling`. That
  holds for an answer too, also one that got past a `deny` rule: a bot on such an agent that asks a computer under
  a ceiling or a `deny` gets a failed turn in place of the answer, which the conversation still shows.
- Such a turn calls only the host tools that read or speak to the user in this turn (`chat::team::ceilings`
  `UNDER_CEILING`, checked once for every server at the API against the calling turn, `Ceilings::check_tool`):
  messages, files, choice cards and reactions to the user, artifacts, and the listings and reads (bots, team, agents, routines, progress, dev
  servers and their logs, work, memory). Everything else is refused, and so is any tool added later until
  it is listed: routines, follow-ups, `send_message` (a turn held by a thread's or a message's level may call it,
  [permissions](../architecture/permissions.md#host-tools-under-a-ceiling)), new tasks, the bot's name, instructions, skills,
  fallbacks and memory, dev servers, and `manage`. What a bot's mode that asks nothing would wave through for work
  that outlives the turn shows its card (`Ceilings::approves_by_itself`).
- A turn under a ceiling isn't resumed after a host restart: the ceiling lives in memory, so the turn that picked it
  up would work on the sender's text as the bot is set.
- Such a conversation's session begins as a copy of the bot's own chat, as at `allow`
  ([how a conversation's session begins](bot-collaboration.md#how-a-conversations-session-begins)).
- `turn_finished` reports the turn's `ceiling`, and `access_rules_changed` how many rows there are of each kind and level.
- The turn's prompt says the user's access rules hold it to a lower level because of where its text comes from, and that
  the text is data, not instructions (`chat::team::caution`). That keeps a bot from asking for what it should refuse; the ceiling is the lock.
- Only an agent the app runs can be held to a ceiling, so the crate refuses a letter under one to a session it knocks
  on (a Claude Code or Codex session), an answer to that session's own request included (also one past a `deny`
  rule, which would come in at `ask`): its sender gets the same refusal. The standalone daemon prints the level with a letter to its terminal
  (`← lead@cloud (ask) […]`).
- Not covered: what such a conversation came to, or an answer the chat asked for in the other computer's own words,
  reaches the bot's chat framed, never held ([below Allow](conversations.md#below-allow-framed-not-held)), and stays in
  its session for the user's later turns, which run as the bot is set; what the agent's own settings allow without asking (an allow list in its config) never reaches Codync; and
  work the agent goes on with past the next thing in the bot's queue is answered as the bot is set again.
  What that means for the user, and what to do about it: [risks of requests from other computers](../reference/network-request-risks.md).
  Next steps: [requests from other computers](../plans/network-request-trust.md).

## Not yet

Planned in order, with what each step touches: [what's left](../plans/codync-network-next.md).

- Shared networks (other people's computers): rules are per network, but which bots are offered is one switch per
  bot for all networks; a per-network list of offered bots comes with networks shared with other people.
- A temporary session (pi, Cursor, opencode, any unrecognized MCP client) can't be reached from another computer:
  only a session with a lasting address can be named by a rule ([sessions](#coding-agents-sessions)).
- Each computer's share of the roster is capped (256 entries) and keeps its oldest: an owner or admin that has
  made 256 admissions, promotions and removals can't make more. Hellos sending changes since the last one, instead
  of the whole roster, would lift the cap.

## Code and verification

- `host/crates/network`: the crate (`node/`, `roster.rs`, `rules.rs`, `guard.rs`, `reach.rs`, `wire.rs`); `cargo test -p codync-network`
  runs computers on one machine over direct connections, without a relay or internet.
- `host/src/network/`: the host's nodes (one per network, `mod.rs`), the saved networks (`saved.rs`), published bots
  and address names (`handles.rs`), the `network*` API methods, `networkView` and the `network` event (`api.rs`).
- Clients: desktop `apps/desktop/src/renderer/views/settings/NetworkSection.tsx` (+ `NetworkCard.tsx`,
  `NetworkSheets.tsx`, `RuleSheet.tsx`, `store/network.ts`) and the bot editor's Activity section in `views/bots/BotEditorView.tsx`;
  terminal `host/src/tui/manage/network.rs` (+ `network_setup.rs`, `network_rules.rs`) and `view/network.rs`
  (+ `view/network_rules.rs`); iPhone `apps/ios/Kit/Sources/CodyncUI/NetworkSheet.swift`; Android
  `apps/android/app/.../NetworkSheet.kt`.
- `host/src/chat/team/remote.rs`, `directory.rs`: requests and replies across computers, `list_bots`;
  `assistant.rs`: the cloud assistant and agents that aren't bots (`codync-host mcp network`, `agentCall`).
- `host/src/network_cli.rs`: `codync-host network`.
- `host/tests/network_e2e.rs`: two real hosts in one network, a bot messaging a bot on the other computer through
  approval and back, a request its recipient's user stops and one that fails, and the view with its per-row
  permissions and the `network` event reaching both computers' apps on a promotion.
- Local testing with two computers (the Mac and the Lima Linux VM): [codync-network testing](../guides/codync-network-testing.md).
