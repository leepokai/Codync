<div align="center">

<img src="assets/icon.png" width="128" height="128" alt="codync-network: three connected nodes forming a c">

# codync-network

**A private network for your agents.**<br>
Connect agents across computers. Direct, encrypted, peer to peer.

[Install](#install) · [Architecture](#architecture) · [API reference](https://docs.rs/codync-network) · [Codync](https://github.com/leepokai/Codync) · [Contributing](#status)

[![Crates.io](https://img.shields.io/crates/v/codync-network?label=crates.io&style=flat&color=30343B&labelColor=202328)](https://crates.io/crates/codync-network) [![CI](https://img.shields.io/github/actions/workflow/status/leepokai/codync-network/ci.yml?branch=main&label=CI&style=flat&color=30343B&labelColor=202328)](https://github.com/leepokai/codync-network/actions/workflows/ci.yml) [![Docs](https://img.shields.io/docsrs/codync-network?label=docs.rs&style=flat&color=30343B&labelColor=202328)](https://docs.rs/codync-network) [![License: Apache 2.0](https://img.shields.io/badge/license-Apache_2.0-30343B?label=license&style=flat&color=30343B&labelColor=202328)](LICENSE)

</div>

---

**Agent Tailscale.** The agents on your computers find and message each other, peer to peer: the bots on your
desktop, your laptop and your Linux box form one private network, the way Tailscale joins the computers themselves.
It is how the bots in [Codync](https://github.com/leepokai/Codync) reach each other across computers, as a
standalone crate, and it reaches [coding agents' sessions](#coding-agents) too.

- **A key is an address.** Each computer has one key, and its public half is how the others reach it, whatever
  network or IP it is on today. No ports to open, no VPN to install.
- **Direct first.** Computers connect straight to each other over QUIC ([iroh](https://iroh.computer)): on the same
  network, or through NATs by hole punching. Only when no direct path exists does traffic go through a relay, which
  sees nothing but ciphertext.
- **Your connector.** Pick how computers reach each other when they can't connect directly: iroh's public relays
  (`public`, for trying it out), your own `iroh-relay` (a URL, and nothing of anyone else's:
  a computer at another relay is reached directly, or connects to this one itself), or no relay at all
  (`private`: same network, Tailscale or a VPN).
- **Invites, not accounts.** A computer joins with a one-time invite, good for an hour. No server decides who is
  in: the roster is a log of signed changes that every member keeps a copy of, and only the owner (the computer that
  created the network) and the admins it names may admit or remove computers. The recovery code shown once at
  creation moves the owner to another computer if it is lost. A removed computer stays removed.
- **Names like ssh.** An agent is `agent@computer` (`reviewer@desk`); a bare `reviewer` finds the one computer that
  offers it, this computer first. A taken computer name gets a number (`laptop-2`).
- **Wakes the agent, or leaves a note.** A message reaches the agent wherever it runs: the app's own agents (Codync's
  bots) through the app, a Claude Code session through the inbox socket Claude Code gives every session (read
  between tool calls while it works, a new turn when it is idle), a Codex thread through `codex queue`. A notice
  wakes no one: it goes in with the next message that does.
- **Quiet by design.** A message costs the receiving agent a turn, so nothing reaches an agent unless an agent sends
  it or someone asks who is around: no presence heartbeats, no status pushes. The receiving computer enforces budgets
  whatever the sender's agents were told: each pair of agents gets a burst of 5 messages and then one every 2
  minutes, and the same words twice within 10 minutes are refused. Each other computer gets a burst of 100 over all
  its agents and then one every 15 seconds; what comes past it waits in its outbox
  (`Node::puts_off` says why), but for an answer that says how a request ended, which isn't counted and goes past the
  waiting ones. A chain's handoffs (A asks B, B's answer makes A
  ask C, …) are counted (`Letter::hops`), never capped: the receiving app holds its own brake on them. A sender's retry of a letter already taken is acknowledged, not delivered again.
- **Letters wait.** A letter for a computer that is asleep waits in the sender's outbox for up to a day and goes
  out when that computer answers again, in the order they were sent (but for an answer that ends a request, above); at most
  200 wait. `Node::forget` takes one back before it goes, and
  `Node::went` says later how one went. One the other computer won't take fails to send as `Refused`.
- **Calls, for the app's own code.** Beside letters, one computer can ask another to do something and wait for the
  answer (`Node::call`, answered from `Node::calls`): the request and its answer, of any size, travel on a stream of
  their own as frames within 1 MiB, checked by a SHA-256 at the end. A call to a computer that is away fails after one
  try (within 24 s, `AWAY_WITHIN`; no outbox), and the caller can cancel it. The network checks only that the caller is a member and hands the
  call over with the caller's key; the app decides what each `op` does and who may. A computer from before calls
  closes the stream without an answer, which the caller reads as too old.
- **One connection per pair, used both ways.** Two computers keep the connection either one opened and ask each
  other over it; a computer with none open to another tries again every 30 seconds, and one that wakes from sleep
  opens new ones within seconds. Each listens on the same UDP port across restarts (kept in its state folder).
  So a computer whose firewall lets in only what it started
  (Windows by default) is still written to, over its own connection, also after the other one restarts.
- **The receiver decides who writes.** Each computer keeps ordered rules of who on the others may write to which of
  its agents (`deny *@laptop → *`), the first match deciding; a sender no rule matches gets the default, `allow` unless the app sets another. A rule is `allow`, `deny`,
  or a ceiling, `auto` or `ask`: the letter is taken and says so (`Message::access`), for an app that can hold its
  agent to asking its user. A letter also carries the level its sender's turn was held to (`Letter::level`,
  `Message::level`): the receiver works on it under the stricter of that and its own rule, so a level only ever
  travels stricter. Such a letter goes as a request of its own (`deliverHeld`), which a computer from before 0.6
  can't read, so it never takes one unheld: the letter waits for it like for a computer that is away. Only an agent
  the app runs can be held to one, so a letter under a ceiling (its rule's or its own) to a session the network
  knocks on is refused. The answer to a request
  this computer sent still gets in, from the computer it asked and to the agent that asked, so a rule added
  meanwhile doesn't strand it (for 8 days, or until an answer that says how it ended); under a ceiling (past a `deny` it comes in at `ask`) only to an agent the app runs.
- **A computer that moves says so.** When its addresses change (a laptop on another Wi-Fi), it signs where it is
  now into the roster and tells the others, so they find it without a restart.

## Architecture

Each computer runs a `Node` with its own key and a copy of the signed roster. Agents use
`agent@computer` addresses; `Reach` determines how the receiving node hands a letter to its target.

![Network architecture: two computers connect directly, with an optional encrypted relay fallback.](assets/architecture.svg)

The solid connection is the preferred direct path. The dashed path is the relay fallback when the
configured connector allows it; `private` disables relays. The relay cannot read letters. The
outbox belongs to the sender and waits for a peer that is unreachable or puts letters off; it is not a central message server.

### How a letter arrives

![Letter delivery flow, including queuing while offline or over budget, duplicate acknowledgement, policy refusal and notices.](assets/message-flow.svg)

The receiver enforces chain, burst and repetition budgets. Delivery IDs prevent a transport retry
from delivering the same letter twice. For Claude Code and Codex, notices wait for a waking
message. `Reach::App` passes both kinds of message to the caller's inbox, where the application
handles wake behavior. Accepted delivery is distinct from an agent's eventual reply.

Diagram sources: [architecture](assets/architecture.mmd) · [message flow](assets/message-flow.mmd).
Render the Mermaid sources with the shared [theme](assets/diagram-theme.json) and a white background.

## Coding agents

What the crate itself does for each agent:

| Agent | Delivers into a running session (`Reach`) | Finds the session an MCP server serves (`sessions`) | Reads and answers its hooks (`hooks`) |
|---|---|---|---|
| Claude Code | yes, through its inbox socket (macOS, Linux) | yes | no |
| Codex | yes, through `codex queue` (waking an idle thread is untested) | yes | yes |
| Copilot CLI, Grok | no | yes | yes |
| Antigravity | no | yes | no |
| opencode | no | only if it sends a session id (1.19.5 doesn't) | no |
| pi, Cursor | no | recognized, but they send no session id | no |
| Gemini CLI, Amp | no | no (an `AgentKind` only) | no |

The `codync-network` command offers Claude Code and Codex sessions. For the others an app keeps their mail
(`Reach::Mailbox`) and gives them tools to read it, as Codync does: its
[supported agents](https://github.com/leepokai/Codync/blob/dev/docs/features/codync-network.md#which-agents-work)
get one with `codync-host network setup`.

## Layers

New ways of working together don't change the layers below them:

| Layer | What it is |
|---|---|
| Computers (`Node`) | keys, the signed roster and its roles, invites, the connector, the outbox |
| Letters (`Letter`, `Message`) | text from agent to agent, `wake` or notice; `reply_to` links letters, `meta` carries an app's own structure untouched |
| Reach (`Reach`) | how a letter gets into the agent: the app, Claude Code, Codex, or a mailbox the app keeps for a session that reads its own mail |
| Budgets (`guard`) | chain length, bursts, repeats |
| Rules (`rules`) | who on the other computers may write to which agents here |

Requests and replies, rooms or shared task boards are patterns of letters, built by the app above the network.

## Status

0.x, developed inside Codync, whose host uses it to carry bot requests between the user's computers, and mirrored
here read-only. The API changes with Codync. Report issues here; send pull requests to
[Codync's `dev` branch](https://github.com/leepokai/Codync) (`host/crates/network`). Messages into Claude Code
sessions and the daemon's control socket work on macOS and Linux; on Windows the crate builds, and those come later.

On a Mac reachable on two IPv4 addresses (Wi-Fi and Ethernet on one network, a VM's gateway), connections *into* the
Mac stall in the handshake: noq-udp 1.4, under iroh, sends the Mac's answer from the wrong address. Codync's host
builds a patched noq-udp (`host/vendor/noq-udp` in Codync's repository); a build of this crate from crates.io has
the bug until a noq-udp release carries quinn-udp's fix (quinn-rs/quinn@a2c55b3681). To get it now, copy that
folder and patch noq-udp with the copy: in an app, `noq-udp = { path = "<copy>" }` under `[patch.crates-io]` in
its `Cargo.toml`; for the daemon, `cargo install codync-network --config 'patch.crates-io.noq-udp.path="<copy>"'`.

## Install

The daemon and its command (`codync-network`), with Rust 1.91 or later:

```sh
cargo install codync-network
```

As a library:

```sh
cargo add codync-network
```

It builds iroh on rustls with ring. An app that already uses rustls with aws-lc-rs takes the other one, so the two
aren't built in together (rustls then can't pick a provider by itself):

```toml
codync-network = { version = "0.6", default-features = false, features = ["tls-aws-lc-rs"] }
```

Only aws-lc-rs has the hybrid post-quantum key exchange: with `tls-aws-lc-rs` computers agree on `X25519MLKEM768`,
with ring on classical X25519.

## Try it

Start the node on each computer and keep it running (a terminal, or a login service):

```sh
codync-network init desk                         # the first computer, its owner; prints the recovery code
codync-network invite                            # prints codync-network:… (one use, one hour)
codync-network join 'codync-network:…' laptop    # on the other computer
codync-network up                                # later runs: the network this computer is in
```

Then, from any terminal or agent on either computer:

```sh
codync-network peers                             # desk  owner  online  terminal
codync-network send terminal@desk hello          # delivered to terminal@desk
codync-network send terminal@desk --notice "tests are green"
codync-network promote laptop                    # the owner makes laptop an admin
codync-network remove laptop [--cascade]         # out for good (--cascade: and whom it admitted)
codync-network recover                           # on another computer: asks for the code; it becomes the owner
codync-network rules deny '*@laptop' reviewer    # laptop's agents can't write to reviewer here
codync-network rules allow lead@laptop reviewer --first   # except lead (the first match decides)
codync-network rules ask '*@cloud' terminal      # cloud's letters to this terminal print as (ask); to a session agent
                                                 # such as reviewer, auto and ask refuse them: nothing holds it to asking
codync-network rules                             # the rules, numbered
codync-network rules remove 2                    # take out rule 2
```

`recover` also reads the code from a pipe; on a terminal the code shows as you type it. In the terminal the node itself
runs in (the only place for commands on Windows), type `recover <code>` on one line.

To put a Claude Code session or a Codex thread on the network, run this in it (or have the agent run it):

```sh
codync-network agent reviewer claude "$CLAUDE_CODE_SESSION_ID" --about "Reviews changes"
codync-network agent coder codex "$CODEX_THREAD_ID" --about "Writes the code"
codync-network agents                            # the agents this computer offers
codync-network agent coder --remove              # stop offering one
```

A message to `reviewer@desk` then shows up in that session, with the command to reply. A Claude Code session that
skips permission prompts holds messages from outside it for your approval, unless its `crossSessionInbound` setting
is `accept`.

`--connector public|private|https://your-relay` picks the connector (default `public`), `--dir` the state folder
(default `~/.codync-network`: the key in `secret.key`, the roster in `network.json`, the agents in `agents.json`,
the rules in `rules.json`, the UDP port in `port`). A Codync host keeps a node per network in `~/.codync` (`network`, `network-…`); never
point two nodes at one folder.

## Use

```rust
use codync_network::{Address, Agent, AgentKind, Connector, Letter, Node, Reach};

let (node, mut inbox) = Node::start(dir, &Connector::Public).await?;
node.join(invite, "laptop").await?;
let coder = Agent { id: "coder".into(), name: "Coder".into(), about: "Writes the code".into(), kind: AgentKind::Codync };
node.set_agents([(coder, Reach::App)]);

let to: Address = "reviewer@desk".parse()?;
node.send(Letter::new("coder", to, "Review src/auth.rs")).await?;   // Delivered, or Queued while desk is away

while let Some(message) = inbox.recv().await {
    println!("{} → {}: {}", message.from, message.to, message.body);
}
```

An agent's `kind` (`AgentKind`: Codync, ClaudeCode, Codex, Gemini, Cursor, Copilot, Opencode, Pi, Amp, Grok,
Antigravity, Terminal, Cloud (one of the user's cloud assistant apps connected to Codync, `x@cloud`), Other;
`AgentKind::ALL`, `as_str` for its wire spelling) says what it is, so others can pick one kind; a kind a computer doesn't know reads as `Other`, and a `match` on it needs a catch-all arm. `set_agents`
sets it to ClaudeCode or Codex for a `Reach::ClaudeCode` or `Reach::Codex` agent.

`Reach::Mailbox { session }` is for a coding agent's session that reads its mail itself (an MCP tool): its letters
come out of the inbox like the app's own agents', but it can't be held to a ceiling, so a letter under `auto` or
`ask` is refused, except an answer to a request it sent. Offer such a session only where a rule opens it:
`rules::opens(rules, address)` is true for an `allow` that names the address (`*` doesn't count). A letter to
it passes only such a rule too (`rules::mailbox_access`: a `*` allow doesn't open it, a `*` deny or ceiling still
applies).

`sessions` tells an MCP server which session of which agent it serves: `AgentKind::of_mcp_client` (the client's
`clientInfo.name`), `session_id(kind, env, meta)` (from the server's environment or a tool call's `_meta`), and
`info` / `busy` (the title and busy/idle the agent writes in its own files).

`hooks` is the turn tier's per-agent part: `hook_input` reads a Codex, Copilot CLI or Grok hook's stdin (the
session and whether it is `PostToolUse` or `Stop`), `hook_output` writes the answer that agent reads back. `post_to_own_claude_session` hands text to the Claude Code
session the calling process runs in (an MCP server it started), on its inbox socket with the token it gave that
child.

`node.changes()` ticks whenever `node.directory()` would show something new (a computer joins or leaves, a role,
name or presence changes, another computer offers different agents), for an app that shows the network live.

- `node.set_rules(rules)` sets who may write to this computer's agents (`Rule::new(Access::Deny, "*@laptop", "*")`).
  A message says what its sender's rule is (`message.access`) and the level it carries (`message.level`): under
  `Access::Auto` or `Access::Ask` in either, have the agent ask its user before it acts. Send a letter from an agent
  you hold to a ceiling with `Letter::level`; `node.reads_levels(computer)` says whether that computer can read one.
  `rules::access` is the same check for an app's own use.
- `node.set_default_access(access)` sets what a sender no rule matches gets (`allow` by default). Set `auto` or `ask`
  only if every agent the app offers is one it runs and holds to a ceiling: a letter under one to a session the
  network knocks on is refused.
- `node.set_senders(names)` lets the app send as agents it doesn't offer (a hosted assistant that asks agents
  elsewhere but can't be asked itself); the answers to its letters still come back.
- `node.set_network_name(Some("home"))` names the network in the invites this computer makes, and
  `read_invite(invite)` reads the network's id and name before joining, for an app in several networks: one
  `Node`, with its own folder, per network.

## Build

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests run two computers on one machine over direct connections, without a relay or internet.

## License

Apache-2.0
