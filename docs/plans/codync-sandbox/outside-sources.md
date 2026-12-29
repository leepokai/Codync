---
description: Read before you run outside sources' work (apps, sessions, cloud assistants, other computers) in the Codync sandbox at every level. Not built.
---

# Codync sandbox: outside sources

Not built: the outside-source part of [the plan](../codync-sandbox.md), and the boundary [trust domains](../../archive/trust-domains.md) stand on.
Its rules (paths, environment, what the user can set, what each OS can hold) are in [the rules](outside-rules.md). What is
decided is in [decided](decided.md), what is open in [D10 and D12 to D34](open-decisions.md), and what is built in
[Codync sandbox](../../features/codync-sandbox.md).

**Changed on 2026-12-17: the Codync sandbox is off by default for every bot and every thread, outside apps' and other
outside sources' threads included** ([decided 10](decided.md)). It reverses the first proposal (2026-12-15), that a
thread an outside app opens almost certainly runs in the sandbox, on by default. The setting is one field per bot, Off /
Codync sandbox / the agent's own sandbox ([decided 9](decided.md)). This page describes how an outside source's turn runs
where the user turned the Codync sandbox on. Decided on 2026-12-20: #1036 stays, as a setting of its own that is on by
default ([decided 13](decided.md)). Still open: how this page's Sandboxed / Not isolated / Off choices fit the one field
(D12), and the rule that an outside source may ask nothing (Allow) only on a bot with some sandbox on (D10).

Read first: [permissions](../../architecture/permissions.md) (levels, ceilings, outside sources),
[MCP access](../../features/mcp-access.md), [codync-network ceilings](../../features/codync-network.md#ceilings-auto-and-ask).
How Codex and Claude Code compare is in [the study](upstream.md#codex-and-claude-code-for-outside-sources-2026-12-14).

## Contents

- [Principle: the source decides, not the level](#principle-the-source-decides-not-the-level)
- [The bot's Sandbox setting](#the-bots-sandbox-setting)
- [By source](#by-source)
- [Threads without a bot](#threads-without-a-bot)
- [What the sandbox doesn't stop](#what-the-sandbox-doesnt-stop)
- [Off and Not isolated](#off-and-not-isolated)
- [What the MCP API says](#what-the-mcp-api-says)
- [Order](#order)
- [Analytics](#analytics)

## Principle: the source decides, not the level

Changed 2026-12-17: the sandbox is off by default (above), so this principle holds
only on a bot where the user turned the Codync sandbox on. There, whether a turn runs in the sandbox depends on where
its text comes from, not on its level:

- Text from outside this computer (an app, a session, a cloud assistant, another computer) runs in an agent process
  inside the sandbox, at every level, Allow included.
- The level only sets the ceiling: whether the agent asks first, and which host tools it may call
  ([permissions](../../architecture/permissions.md#levels)).
- This is how Codex combines its two settings: `workspace-write` with approval `never` asks nothing and still runs
  inside the sandbox.

Example: app X is at Allow on bot A. Its thread runs in Bypass and asks nothing. Changing the project's files works;
`rm -rf ~/Documents` fails.

## The bot's Sandbox setting

| Setting | Default | Example |
|---|---|---|
| **Outside sources** (one choice of three): **Sandboxed**, **Not isolated**, **Off** | Was Sandboxed. Since 2026-12-17 the Codync sandbox is off by default ([decided 10](decided.md)); that isn't this row's **Off**, the gate that refuses outside sources. Which of the three choices the new default maps to is open (D12) | Off: app X can no longer make this bot act, only list and read. Not isolated: app X's threads run as today, outside the sandbox |
| **Also on this computer** (outside only / everything) | outside only | everything: your own chat and threads may change only the listed folders too |
| **Writable folders** | the bot's project and its own folder (listed, not removable); more can be added | add `~/notes` so the bot can keep notes |
| Locked (not settable) | git hooks and config, agent settings, editor tasks, login items; for an outside turn also the bot's memory and instruction files | an app's thread can't change `.git/hooks/pre-commit` or the bot's `MEMORY.md` |
| Hidden (not settable) | Codync's data folder, `~/.ssh`, `~/.aws`, shell rc files and the rest of today's list | `cat` on a file in Codync's data folder fails in an outside thread |
| Network | the bot's own [network choice](../../features/codync-sandbox.md#a-bots-network), built since: on an allowlist a blocked domain asks with a card ([decided 11](decided.md)) | — |
| Probe | full / partial (its gaps listed) / unsupported (with the reason; the switch disabled) | "This Linux computer has no bubblewrap: sudo apt install bubblewrap" |

## By source

| Source → where it enters | Policy (Sandboxed) | Off |
|---|---|---|
| An app (Ask, Auto or Allow) → `thread_launch` | the outside profile: the thread's folder and its `.git` writable, plus the user's folders; a token scoped to the thread | refused (`sandbox_off`); Read still works |
| An app → `send_message` | the whole two-bot conversation (`groupchat-*`, its own process) runs the outside profile | refused |
| An app, even at Allow → `send_message` to a thread of this computer | that thread has no sandbox; since #1116 [trust domains](../../archive/trust-domains.md#the-one-rule) deliver it under the app's level (D18) | refused |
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
  unverified, not gaps: allowed, listed under "partial". This would replace #1036's "Auto falls back to Ask", which stays for now ([decided 13](decided.md)).
- **A turn from `send_message`**: the conversation has its own actor, process and session, so it can run sandboxed
  while the bot's own chat doesn't. `Profile::of_in` knows only threads today and needs the conversation case.
  Because the domain decides, a ceiling that moves from Ask to Allow mid-conversation needs no restart. Your own
  words in that conversation run in the sandbox too, as every turn there runs under its ceiling today. The
  conversation's token needs a new grant: answer this peer (`send_message` `replyTo`), `add_task` to its own box at
  Allow, nothing else (to design).
- **This computer's chats and threads**: untouched under "outside only". Plan threads are always read only.
## Threads without a bot

No-bot threads live in a hidden box ("Agents", `host/src/chat/work/plain.rs`), with no bot settings of their own. A
user's thread takes its agent from the user's choice (`lastPlainThread`). An app can open one when its `plain_threads`
allows it, in a folder under its `folders`, or else in an own folder at `<data>/threads/<task>`
([MCP access](../../features/mcp-access.md), [work](../../features/work.md)).

- **Where the setting lives**: on the no-bot box's own config, the same `BotConfig.sandbox` field a bot has, so
  `Profile::of` reads it the same way. It shows in the computer's settings as "Threads without a bot", with the same
  three choices. Not per thread at launch, and not carried by `lastPlainThread`: a security setting shouldn't follow
  whichever thread came last.
- **An app's no-bot thread** runs the `Outside` profile. Its writable folder is the folder the app gave (checked
  against the app's `folders` as today), else its own folder. Example: app X opens a Codex thread with
  `folder: ~/projects/web`. It may change `~/projects/web` and its `.git` (not `hooks` or `config`). Without a folder
  it may change only `<data>/threads/<task>`, revealed inside the hidden data folder.
- **The user's own no-bot thread** isn't sandboxed by default: it is this computer's ("outside only"). With "also on
  this computer", it runs the `Local` profile in the folder the user picked.
- **The UI**: the computer setting holds it. The New thread page shows a read-only line under the folder chip when an
  app would be sandboxed or refused there ("Apps' threads here run sandboxed"), with a link to the setting. Off, on the
  no-bot box, means apps can't open no-bot threads at all, the same as turning `plain_threads` off for every app.
- **Windows**: MXC refuses a writable folder inside the data folder, so no-bot own folders move to a folder of their
  own outside it (`%LOCALAPPDATA%\Codync\threads`), on every OS for one rule (D32).

## What the sandbox doesn't stop

Stated in the docs and in the setting's disclosure:

- **Files it can read can leave.** The network is open and everything but the hidden list is readable: an outside
  thread can read the project's `.env` and send it with `curl`.
- **`git push` over HTTPS may still work**, through the keychain's credential helper (not checked yet); over SSH it
  doesn't, since the keys are hidden and `SSH_AUTH_SOCK` is dropped.
- **The agent's own login is reachable**: its login file or keychain item, which it needs to run.
- **Shared temp**: `/tmp` stays writable for every sandbox, so two sandboxed threads can see files each other left
  there outside their private `TMPDIR`.
- **The caller isn't inside it.** A session without a token runs outside Codync; the sandbox limits only what outside
  text makes the bot's agent do.
- **Loopback stays open** (decision of 2026-12-14, [Codync sandbox](../../features/codync-sandbox.md#host-integration)), and on Landlock and Windows so do daemon sockets.

## Off and Not isolated

The setting has three choices (how they fit the one field and the new default is open, D12). **Sandboxed** runs
outside work as above. **Off** here is the gate, not the sandbox being off: outside sources can't
make the bot act (refused `sandbox_off`, Read still works), and nothing runs unsandboxed. **Not isolated** lets the
user run outside work without the sandbox, as today, after a plain statement of the risk. The plan's defaults for
Not isolated, each open (D12, D21, D22):

- Choosing it shows what it allows, in concrete words: "An outside app's thread will run with your full
  account: it can read and change any file you can, including other projects and keys, and run any command."
- Choosing it asks once more (a system confirmation).
- While chosen, the bot and every outside thread on it show "Not isolated".
- It doesn't widen anything else: outside calls at Auto or Ask keep their ceilings.
- An unsupported computer offers Off and Not isolated only.

## What the MCP API says

Proposed: every call that starts or reaches a turn (`thread_launch`, `thread_send`, `send_message`) returns
`sandbox: {state: "full" | "partial" | "notIsolated" | "unsupported", reason?}` (a bot set to Off refuses the call) and the `level` the call acts at. Not the
writable or hidden paths: the list is itself information an outside caller doesn't need. `bot_list` carries the same
`sandbox` per bot, so a caller can check before it asks. The tool descriptions say outside work runs sandboxed. A call
on a bot set to Not isolated returns a `warning` saying so.

## Order

1. **#1036** (merged 2026-12-14, stage 0 of [trust domains](../../archive/trust-domains.md#stages)): app threads below Allow run
   sandboxed by host policy; where that can't run, Auto falls back to Ask. Since 2026-12-20 the user can turn it off for
   a bot ([decided 13](decided.md)).
2. **This plan**: the bot's setting, Allow included, conversations, sessions, cloud assistants and other computers;
   unsupported means refused.

## Analytics

`sandbox_outside_turn` (`source`: `app`, `session`, `cloud`, `computer`; `state`; `outcome`: `ran`, `refused_off`,
`refused_unsupported`), `sandbox_setting_changed` (`outside`, `scope`, `writable` count, `box`: `bot` or `noBot`),
`sandbox_setting_refused` (the validation `reason`), `sandbox_blocked` ([when something is blocked](outside-rules.md#when-something-is-blocked)),
and the probe's state in `hello`. Never paths.
