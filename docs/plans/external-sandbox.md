# Sandbox for outside sources

**Status: planned** (2026-12-15), not built. Part 3 of [codync-sandbox](codync-sandbox.md#3-bot-sandbox-switch-next),
and the boundary [trust domains](trust-domains.md) stand on. The owner's direction: a thread an outside app opens
almost certainly runs in the sandbox, on by default; the user can turn that off, with the security risk stated
plainly; the MCP API may say whether a call runs sandboxed and how far its rights go.

Sources of truth (read them first): [codync-sandbox](codync-sandbox.md) (the crate, plan threads, Windows),
[permissions](../architecture/permissions.md) (levels, ceilings, outside sources), [MCP access](../features/mcp-access.md),
[codync-network ceilings](../features/codync-network.md#ceilings-auto-and-ask), [trust domains](trust-domains.md).

## Principle: the source decides, not the level

Whether a turn runs in the sandbox depends on where its text comes from, not on its level:

- Text from outside this computer (an app, a session, a cloud assistant, another computer) runs in an agent process
  inside the sandbox, at every level, Allow included.
- The level only sets the ceiling: whether the agent asks first, and which host tools it may call
  ([permissions](../architecture/permissions.md#levels)).
- This is how Codex combines its two settings: `workspace-write` with approval `never` asks nothing and still runs
  inside the sandbox.

Example: app X is at Allow on bot A. Its thread runs in Bypass and asks nothing. Changing the project's files works;
`rm -rf ~/Documents` fails.

## How Codex and Claude Code do it (2026-12-14)

| | Codex | Claude Code |
|---|---|---|
| Switch | `sandbox_mode`: read-only, workspace-write, danger-full-access | `sandbox.enabled`, off by default |
| Writable | cwd, `/tmp`, `$TMPDIR`, `writable_roots` | cwd, `$TMPDIR`, `--add-dir`, `filesystem.allowWrite` |
| Locked inside writable roots | `.git`, `.codex`, `.agents`, `.aws` | `.claude`, `.mcp.json`, `.git/hooks`, `.git/config`, shell rc, editor settings |
| Reading | wide; permission profiles can deny paths | wide; hides `~/.ssh`, `~/.aws`, gcloud, `~/.gnupg`; `denyRead` |
| Network | off in workspace-write, a domain allow list through a proxy | a proxy with `allowedDomains` |
| Approvals | a separate `approval_policy` | the permission mode first, then the sandbox |
| Escape | the model asks to escalate; rules run some commands outside | `dangerouslyDisableSandbox`, or strict mode |
| Wraps | tool commands only | Bash only |
| Per OS | Seatbelt, bubblewrap + seccomp, Windows MXC | Seatbelt, bubblewrap, no native Windows |

Codync takes the writable list, locked paths inside it, sandbox and approvals as two separate axes, wide reading,
and the same mechanism per OS. Where it differs:

- **Network can't be off by default.** Codync wraps the whole agent, which must reach its model's API. A switch comes
  with a domain allow list proxy.
- **No escalation and no "run this once outside"** ([decided](codync-sandbox.md#decided)): more access means another
  writable folder.
- **Credentials hidden by default.**
- **A scope choice** (outside only, or everything), because what Codync mainly guards against is outside text.

## The bot's Sandbox setting

| Setting | Default | Example |
|---|---|---|
| **Outside sources** (one choice of three): **Sandboxed**, **Not isolated**, **Off** | Sandboxed, where this computer supports it | Off: app X can no longer make this bot act, only list and read. Not isolated: app X's threads run as today, outside the sandbox |
| **Also on this computer** (outside only / everything) | outside only | everything: your own chat and threads may change only the listed folders too |
| **Writable folders** | the bot's project and its own folder (listed, not removable); more can be added | add `~/notes` so the bot can keep notes |
| Locked (not settable) | git hooks and config, agent settings, editor tasks, login items; for an outside turn also the bot's memory and instruction files | an app's thread can't change `.git/hooks/pre-commit` or the bot's `MEMORY.md` |
| Hidden (not settable) | Codync's data folder, `~/.ssh`, `~/.aws`, shell rc files and the rest of today's list | `cat` on a file in Codync's data folder fails in an outside thread |
| Network | no switch; the section says "network isn't limited yet" | — |
| Probe | full / partial (its gaps listed) / unsupported (with the reason; the switch disabled) | "This Linux computer has no bubblewrap: sudo apt install bubblewrap" |

## By source

| Source → where it enters | Policy (Sandboxed) | Off |
|---|---|---|
| An app (Ask, Auto or Allow) → `thread_launch` | the outside profile: the thread's folder and its `.git` writable, plus the user's folders; a token scoped to the thread | refused (`sandbox_off`); Read still works |
| An app → `message_bot` | the whole two-bot conversation (`groupchat-*`, its own process) runs the outside profile | refused |
| An app, even at Allow → `thread_send` to a thread of this computer | that thread has no sandbox | refused, until [trust domains](trust-domains.md)' card |
| A session without a token | as an app | refused |
| A cloud assistant (a thread or a letter) | as an app | refused |
| Another computer's bot → a request | the conversation runs the outside profile; the ceiling follows the network rule | refused; the letter returns `sandbox_off` |
| A thread an outside conversation adds with `add_task` (Allow only) | inherits the outside profile and domain | — |

Cases:

- **Allow from outside**: no ceiling (Bypass, any mode) and still in the sandbox. This goes further than the
  app-thread sandbox in #1036, which covers app threads below Allow.
- **Unsupported computer, or an agent with gaps** (Hermes, Cline, Devin, Amp, Junie, Cortex): the switch is locked
  with its reason and the bot takes no outside work. The caller gets the reason ("bot A's agent (Hermes) can't run in
  the sandbox"). A fallback chain skips such an agent for an outside turn. Cursor and custom-command agents are
  unverified, not gaps: allowed, listed under "partial". This replaces #1036's "Auto falls back to Ask".
- **A turn from `message_bot`**: the conversation has its own actor, process and session, so it can run sandboxed
  while the bot's own chat doesn't. `Profile::of_in` knows only threads today and needs the conversation case.
  Because the domain decides, a ceiling that moves from Ask to Allow mid-conversation needs no restart. Your own
  words in that conversation run in the sandbox too, as every turn there runs under its ceiling today. The
  conversation's token needs a new grant: answer this peer (`message_bot` `replyTo`), `add_task` to its own box at
  Allow, nothing else (to design).
- **This computer's chats and threads**: untouched under "outside only". Plan threads are always read only.

## What the sandbox doesn't stop

Stated in the docs and in the setting's disclosure:

- **Files it can read can leave.** The network is open and everything but the hidden list is readable: an outside
  thread can read the project's `.env` and send it with `curl`.
- **`git push` still works**, through the keychain or ssh-agent: an app at Allow in Bypass can push to `origin`.
- **The caller isn't inside it.** A session without a token runs outside Codync; the sandbox limits only what outside
  text makes the bot's agent do.
- **Loopback and local daemons stay open** ([decided](codync-sandbox.md#decided)).

## Off and Not isolated

The setting has three choices. **Sandboxed** runs outside work as above. **Off** is the gate: outside sources can't
make the bot act (refused `sandbox_off`, Read still works), and nothing runs unsandboxed. **Not isolated** lets the
user run outside work without the sandbox, as today, after a plain statement of the risk. The plan's defaults for
Not isolated, each an [open decision](#open-decisions):

- Choosing it shows what it allows, in concrete words: "An outside app's thread will run with your full
  account: it can read and change any file you can, including other projects and keys, and run any command."
- Choosing it asks once more (a system confirmation).
- While chosen, the bot and every outside thread on it show "Not isolated".
- It doesn't widen anything else: outside calls at Auto or Ask keep their ceilings.
- An unsupported computer offers Off and Not isolated only.

## What the MCP API says

Proposed: every call that starts or reaches a turn (`thread_launch`, `thread_send`, `message_bot`) returns
`sandbox: {state: "full" | "partial" | "notIsolated" | "unsupported", reason?}` (a bot set to Off refuses the call) and the `level` the call acts at. Not the
writable or hidden paths: the list is itself information an outside caller doesn't need. `bot_list` carries the same
`sandbox` per bot, so a caller can check before it asks. The tool descriptions say outside work runs sandboxed. A call
on a bot set to Not isolated returns a `warning` saying so.

## Order

1. **#1036** (open, the first step of [trust domains](trust-domains.md#the-sandbox-comes-first)): app threads below
   Allow run sandboxed by host policy, with no setting; where that can't run, Auto falls back to Ask. Merge it as it is.
2. **This plan**: the bot's setting, Allow included, conversations, sessions, cloud assistants and other computers;
   unsupported means refused.

## Analytics

`sandbox_outside_turn` (`source`: `app`, `session`, `cloud`, `computer`; `state`; `outcome`: `ran`, `refused_off`,
`refused_unsupported`), `sandbox_setting_changed` (`enabled`, `scope`, `writable` count), and the probe's state in
`hello`. Never paths.

## Open decisions

Recommended answers in bold; "owner" where it waits for the owner.

1. The setting's choices and default: Sandboxed / Not isolated / Off? **All three, Sandboxed by default**: Off by
   default would stop every app at Auto today; Not isolated is the owner's "turn it off with the risk stated".
2. Does Allow run sandboxed too? **Yes**: Allow on one bot isn't Allow on the whole computer.
3. Unsupported: refuse, fall back to Ask, or let the user choose? **Refuse by default (Off), with Not isolated
   offered**; Read still works. Cost: Windows service
   mode and agents like Hermes take no outside work.
4. Your own other computers (network rule `allow`) too? **Yes, one rule**; with the default on, little changes.
5. An "also on this computer" choice? **Yes, default outside only.**
6. Can an outside turn write the bot's memory and instruction files? **No, locked.**
7. Can an app `thread_send` to a thread of this computer? **No, until the trust-domain card.**
8. User-added hidden paths (`.env`) in v1? **Not yet; with the network allow list.**
9. Unverified agents (Cursor, custom commands)? **Allowed, marked unverified.**
10. #1036 as it is, or changed to refuse first? **As it is; part 3 changes it to refuse.**
11. Where Not isolated or Off is set: per bot, per app, or per app × bot? **Per bot** (owner): one setting where the
    agent runs; per app × bot would be a column on today's app → bot access rows, if asked later.
12. Not isolated's disclosure: how concrete, a second confirmation, a lasting "Not isolated" mark, and lowering outside
    levels while chosen? **Concrete examples, a second confirmation, the lasting mark; no automatic lowering** (owner).
13. Which sources: app threads only, or also `message_bot` conversations, other computers and cloud assistants?
    **All outside sources; this computer stays out by default.**
14. What the API returns: a boolean, or full / partial / off / unsupported with a reason? Writable and hidden paths
    (more detail is itself a leak)? The tools it may use? Checkable before a call? In the tool descriptions? A warning
    when off? **The state with a reason, the level, no paths, no tool list (the level implies it), `bot_list` before a
    call, a line in the descriptions, a warning when Not isolated.**
