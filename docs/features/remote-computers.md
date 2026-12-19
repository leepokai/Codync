# Remote computers

**Being built** (2026-12-19), phase by phase, from part A of the [plan](../plans/remote-computers-and-groups.md). A bot
stays on its home computer (its agent, sign-ins, memory, skills) and works in a folder, a shell and on the screen of
another of the user's computers in the same codync-network, through Codync tools that run there. What is built so far
is below; the rest, and every decision, is in the plan.

| Phase | State |
|---|---|
| 0 spikes | **Done**: calls (below), and which agents load Codync's MCP servers ([plan](../plans/remote-computers-and-groups.md#a1-what-the-bot-gets)); the sandbox around one command with A2 |
| A1 calls and grants | **Built** |
| A2 the `remote` tools, the bot's Other computers, every client | planned |
| A3 the remote's screen | planned |

Sources of truth: [codync-network design](../design/codync-network.md#letters-quiet-by-design) (calls beside letters),
[connections](../architecture/connections.md) (the network is the only host-to-host link),
[analytics events](../reference/analytics-events.md).

## Calls

Letters go on at once and are answered by another letter; a tool on another computer has to wait for its result, and
a file or a screenshot is bigger than a letter. So codync-network carries **calls** too, for the hosts' own code
(never an agent's turn): `Node::call` opens a stream on the connection the two computers keep, and the answer comes
as frames (`Started`, `Chunk`s, `Done` or `Failed`) of any total size. The design: [codync-network
design](../design/codync-network.md#letters-quiet-by-design).

On a host, `host/src/network/calls.rs` takes each network's incoming calls and routes them by `op` (`Op`); a feature
adds its ops there and answers them in its own module. `network::calls::ask` makes a call and reports it
(`remote_call`). The calling computer is known by its network key, never by the name it goes by.

| Op | Answered by | Does |
|---|---|---|
| `grants` | `remote_work` | what this computer lets the calling bot do here, its OS, its Codync version, its ops, and whether its screen can be used now (`computerUse`) |
| `revoke` | `remote_work` | the calling bot gives up its own grant here |

Measured (phase 0, this Mac mini, two nodes direct over loopback, release build): a 100 MB answer in 1.4 s (74 MB/s);
a 3 MB one well under a second. A request a computer can't read (an older host's view of a call) ends its stream with
no answer, which the caller shows as "Codync on vps is too old for this".

## The grant

What bots of other computers may do on this computer is set **here**, per bot of another computer, and is **off by
default**. A grant (kv `remote_grants`, `remote_work/grants.rs`) names the network, the computer by its network key
(so a computer renamed, or another that takes its old name, never inherits it), the bot's address name there or `*`
for all its bots, and what it gives:

| Grant | Allows | Implies |
|---|---|---|
| `files` | reading, writing and searching files in the granted folders | — |
| `shell` | running commands with a granted folder as the working directory, as this computer's user | files |
| `screen` | seeing and controlling this computer's screen | — (separate) |

- Folders are checked when set: full paths of folders that exist here, kept canonical (symlinks followed), at most 32.
  Files and shell need at least one.
- A computer that leaves the network loses its grants here at once (`remote_work::prune` on every roster change,
  and when this computer leaves a network). Pruning is per network: a network still starting (no members read yet)
  never drops another network's grants.
- What each grant was used for is kept here 30 days (`remote_activity`, `store/remote_activity.rs`: time, computer,
  bot, op, path or command, outcome), never sent anywhere.

Methods (any device that reaches this computer, a paired phone included; never a bot's sandboxed token):
`remoteGrants` (every grant, with its computer's name now and whether it is online), `setRemoteGrants {network?,
computer, bot, files, shell, screen, folders}` (all off revokes), `remoteActivity {computerId?, bot?, limit?}`;
and on the home side `remoteGrantsThere {network?, computer, bot}`, which asks that computer now (`computer` may also
be `name.network`).

The terminal: `codync-host network grants` lists them, `grants set <computer> <bot> --files --shell --screen --folder
<path>` sets one (no flags revokes), `grants ask <computer> <bot>` asks another computer what it lets this one's bot
do, `grants activity` shows what other computers' bots did here.

## Limits (A1)

- **Nothing uses a grant yet.** The `remote` tools come with A2; until then a grant is only stored, listed and asked
  for, and no app shows grants (the methods and `codync-host network grants` only).
- **The activity list stays empty for now.** Only a `revoke` call writes a row (an asked `grants` isn't recorded), and
  nothing in the apps or the CLI sends `revoke` yet; the host test `network::calls` covers the row.
- **An away computer takes up to `AWAY_WITHIN` (24 s) to show as away**, not an instant failure: a kept connection
  gets 4 s to answer `Started` (else it is stale and dropped), then one new dial of up to 10 s and 10 s to open the
  stream. Measured on two hosts on one Mac: 10 s with no kept connection, 14 s right after a call kept one.
  `remoteGrantsThere` waits 30 s (`ASK_GRANTS_FOR`, tested to stay above `AWAY_WITHIN`), the CLI 5 s more.
- **Saved grants that can't be read grant nothing and block changes**: every bot reads no grant, and every
  `setRemoteGrants`, a bot's revoke and pruning are refused, so what was saved is never written over. Nothing
  in the apps or the CLI clears it; the kv value `remote_grants` has to be fixed or removed by hand.
- **A retry with the id of a call still running is refused** ("a call with this id is already running"); finished
  answers aren't kept yet (A.9 of the plan).

## Analytics

`remote_call`, `remote_call_served`, `remote_grant_changed`: [analytics events](../reference/analytics-events.md).
Never a path, a command or a name.
