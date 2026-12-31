---
description: Read before you change how threads of one bot talk to each other, or when you ask why they get an overlap notice and not a lock.
---

# Thread communication: when to talk, and through what

Design decision (2026-12): how threads of one bot avoid breaking each other's work. The feature itself:
[threads talking to each other](../features/work.md#threads-talking-to-each-other) and the
[overlap notice](../features/work.md#overlap-notice).

## Contents

- [What we do](#what-we-do)
- [Why](#why)
- [Why `send_message`, not Claude Code's or Codex's own messaging](#why-send_message-not-claude-codes-or-codexs-own-messaging)
- [Why thread-to-thread delivery doesn't go through codync-network](#why-thread-to-thread-delivery-doesnt-go-through-codync-network)
- [Where it is in the code](#where-it-is-in-the-code)

## What we do

| When | Who acts | How |
|---|---|---|
| The chat knows two tasks will change the same code | the chat | queues the later one with `after`; if they must run side by side, says in each brief what the other one is doing (prompt only) |
| Two working threads' changes would conflict now | the host, on the watchdog's beat, apart from its look | merges the two checkouts in memory (`git merge-tree`), every working thread of the bot whoever started it, one in the project's own folder too; tells the later thread once per file (without leaking unseen titles to an app thread), no reply wanted |
| The told thread's change goes the opposite way to the other's (not only the same lines) | the told thread | `send_message` once: what it does and why. The other answers from a copy of its session (agree, or its own way and why), and what they settle on reaches it as a note; whatever is left the one that merges second resolves (prompt only) |
| A thread changed something others must follow (a function signature, a data format, a name, a repo-wide convention) | that thread | `send_message` to each working thread it concerns, once: what changed, from what to what, what they must do |
| Anything else (progress, which files I touch, "FYI") | nobody | not said |

Not built, on purpose: file locks, periodic syncs, broadcasting progress, a model judging overlap, a new limit switch
(the old `limits.threadMessages` is gone since 2.65.0: the bot's **Limit conversation rounds** covers a chain between threads, off by default). The notice is on by default: it is a feature, not a brake.

## Why

### What the research measured

- **Talking more doesn't make agents succeed more.** CooperBench (Khatua et al., 2026; 652 tasks, five models) found
  that letting agents message each other lowers merge conflicts, but the difference in success is "not statistically
  significant", and an agent spent up to 20% of its steps on communication (Claude; the other models 3-16%).
  Sending a plan in the very first turn goes with a conflict rate of 29.4% against 51.5% (an observation, not an
  experiment).
  <https://arxiv.org/abs/2601.13295>
- **What breaks is a change the other doesn't know about, and a note fixes it.** "Passes Alone, Fails Together"
  (Xia, Wu, Park, 2026; EXPRESS '26) made interface changes that two agents couldn't see of each other: GPT-5.5 broke
  105 of 108 runs, and a complete, correct note of the other change recovered 89 of them. On real Django pull
  requests, interference was rare: 1 of 834 runs (417 pairs). The authors say the made-up rate does not measure how
  common it is in the wild; the note was a full description of a finished change, not a live chat.
  <https://arxiv.org/abs/2609.25396>
- **Text conflicts aren't all of it.** Crystal (Brun, Holmes, Ernst, Notkin, FSE 2011; Git, Perl 5 and Voldemort, 5,355
  merges): about one third of conflicts merge textually and then fail the build or the tests (1% build failures and 6%
  test failures against 266 textual conflicts, "67% of all conflicts").
  <https://homes.cs.washington.edu/~mernst/pubs/vc-conflicts-fse2011.pdf>
- **Cheap signals predict badly, same-place signals well.** Accioly, Borba et al. (MSR 2018; 45 Java projects, 5,647
  merge scenarios): editing the same method predicts a conflict with precision 56.7% and recall 80.9%; editing methods
  that call each other only 8.9% and 13.2% (the authors call precision a lower bound and recall an upper bound).
  <https://pauloborba.cin.ufpe.br/publication/2018analyzing_conflict_predictors_in_open-source_java_projects_from_github_and_travis_ci/2018MSRSemistructuredMergeConflictPredictors.pdf>
  Leßenich et al. (ASE '17; 163 projects, 21,488 merges): how many files two sides both changed correlates with
  conflicts only at Spearman 0.40, which the authors call medium and still reject as an indicator.
  <https://www.se.cs.uni-saarland.de/publications/docs/LSA+17ase.pdf>
- **Telling people about concurrent edits is useful in practice.** Microsoft's ConE (Maddila et al., 2021) flags open
  pull requests that edit the same things, with light heuristics and no trial merge: in 234 repositories it made 775
  recommendations, 554 (over 70%) rated useful by the people who got them (self-rated).
  <https://arxiv.org/abs/2101.06542>
- **Coordination costs.** Kim et al. (Google Research, DeepMind, MIT; 260 configurations, six benchmarks, one of them
  SWE-bench Verified): token overhead against one agent was +58% (independent) to +515% (hybrid), and tasks one agent
  already solves above 45% got worse with more agents. Without a coordinator, wrong steps in the traces were amplified
  up to 17.2x, errors in the results only 1.1x to 1.3x. More: [agent collaboration research](agent-collaboration-research.md).
  <https://arxiv.org/abs/2512.08296>
- **Tools that did the same thing.** Claude Code's agent teams (experimental, off by default) have teammates message
  each other and tell you to give each teammate its own files; they use "significantly more tokens"
  (<https://code.claude.com/docs/en/agent-teams>). Cursor wrote that file locks among parallel agents failed: agents
  held them too long or forgot them, "twenty agents would slow down to the effective throughput of two or three"
  (a vendor's account, not an experiment; the lock was on a shared task file; <https://cursor.com/blog/scaling-agents>).
  Clash does what the host does here, `git merge-tree` between worktree pairs without touching the repository
  (<https://github.com/clash-sh/clash>; its README doesn't say whether uncommitted changes are included).

### What we infer from it (ours, not measured)

- Messages are worth sending when they carry what the other side cannot see (a changed interface), and not otherwise.
  So the rule asks a thread to speak only then, once, with the whole fact (what, from what to what, what to do).
- Code can see overlap for free; a model reading both threads costs tokens each look. So the host looks, with a trial
  merge, and speaks only when the conflict is real.
- A trial merge says nothing of the build-or-test third (Crystal). Accepted: that is the thread's own final check, and a
  second trial (build both) would cost minutes of CPU every five minutes.
- Counting shared files alone would warn too often (Leßenich). Requiring a real text conflict in a file both threads
  changed themselves makes each notice rarer and more exact.
- Locks are the thing already seen failing (Cursor), so none.
- Who may talk follows the unified `min` rule ([trust domains](../archive/trust-domains.md), decided 2026-12-17): every
  working thread of one bot takes part, and each message carries its sender's level so the recipient's side session runs at
  `min(sender level, recipient mode)`; its own turn isn't touched. The conflict notice always goes to the later-started
  thread, omitting the other thread's title when an outside app's thread may not see it (`names::sees_title`).
- Talk costs steps (CooperBench's up to 20%) without clearly raising success, so a conflict gets one round at most:
  the later thread speaks only when the two go opposite ways, the earlier answers once if at all, and the merge
  settles the rest. Prompt words, not a host block: every brake is off by default.

### What our own repository looks like

Measured by the research task before this change (figures as handed over; this change did not recompute them): of 930
pairs of pull requests open at the same time, 49% shared at least one file, 17% once files that nearly every change
touches were left out. Of 33 text conflicts after leaving out the release merges, 12 were only in release notes,
language files, generated files or lockfiles, and 7 touched source code. That is why the notice leaves those out, and
why the way to leave a file out is a `.gitattributes` line (`-codync-notice`, `linguist-generated`) a repository
writes for itself instead of a list inside the host.

## Why `send_message`, not Claude Code's or Codex's own messaging

Checked against the official docs and the installed builds (Claude Code 2.1.345, Codex 0.167.0).

- **Claude Code** can message other sessions on the same computer by itself since 2.1.224 (`SendMessage` and
  `ListAgents`), on by default, also in `-p` sessions like the ones Codync starts. Delivery is over a socket on the
  computer, so it works behind Codync's back: the user sees nothing in Codync, and it can't reach a Codex thread.
  Official: <https://code.claude.com/docs/en/cross-session-messaging>. Every bot session closes it (threads first,
  since 2026-12-19 the bot's chat, group chats and conversations too, unless the user allows it in the bot's Limits):
  `crossSessionInbound: "refuse"` (a session drops what other sessions send it, so the chat and other threads can't
  reach it that way) and a `ListAgents` deny rule (it can't list them). `SendMessage` itself stays allowed, since
  denying it also stops resuming the thread's own subagents (the page above says so). `acp/claude.rs:
  refuse_peer_sessions`; the switch and the other agents: [bot
  collaboration](../features/bot-collaboration.md#the-agents-own-session-messaging). Agent teams are
  off by default and don't run in `-p` sessions (<https://code.claude.com/docs/en/agent-teams>).
- **Codex**: every Codync session is a Codex thread on an `app-server` process of its own, so another thread isn't
  in its reach. Its subagents (`multi_agent`, on) talk within one session's tree only, and are left alone.
  From its source (not tried): `send_input` takes any thread id inside one app-server process; with one process per
  thread that doesn't arise.
- Other agents: Qwen Code has the same kind of channel, closed the same way; the rest, checked in their official
  docs on 2026-12-19, have none Codync can close ([bot
  collaboration](../features/bot-collaboration.md#the-agents-own-session-messaging)).

So between threads there is one way to talk: `send_message`, which the user can read in each thread, which works the
same for every agent, and which Codync counts and limits.

## Why thread-to-thread delivery doesn't go through codync-network

Scope: only how a message gets from one **thread** of a bot into another thread's session. (How a bot reaches bots on
other computers or the user's own coding agents is codync-network's job and is unchanged.)

The reasoning behind it: *codync-network's MCP side exists for coding agents Codync did not start: they have to read
their mail themselves (pull), be told at their next step by a hook, or be pushed through an inbox socket. A thread is
started by the host, which holds the agent's session over ACP, so the host should put the message into the session
itself and not use those workarounds. The sending side can stay a tool (`send_message`) that says what to pass on;
delivery goes over ACP.* Checked against the code and the ACP spec, this is **right**, with three details to keep
straight:

- **Right: the host delivers directly.** A message from one thread to another is a request of their conversation
  ([work](../features/work.md#threads-talking-to-each-other)): the host forks the receiver's session into a side
  session (`groupchat-<conv>.<thread>`) and prompts it over ACP, and that side session's reply goes back to the
  sender, whose task waits for it; the receiving thread's own turn is never interrupted, and what its side session hands
  on reaches it as words at its next step (`_session/steering` into a running turn, or its next prompt,
  `agent/bot/steer.rs`). Nothing goes over a network, a mailbox or a hook. codync-network exists for the
  agents the host does *not* run: bots on other computers (a letter over iroh, turned into a bot request there) and
  coding agents the user started themselves (Claude Code, Codex and the rest, which get a mailbox they read with
  `check_inbox`, told of new mail by an inbox socket, a hook or on their next call:
  [coding agents' sessions](../features/codync-network.md#coding-agents-sessions)). For those there is no stdio to
  write to, so letters and an MCP server are the only way in. For a thread there is, so none of it is needed.
- **Detail: the sending side is a tool, as the scope above allows.** An agent says something to the host only by calling a tool; ACP has no
  channel for "send this to another session". So `send_message` is a tool on Codync's `chat` MCP server (and
  `work_status` the same). What the host skips is the receiving side's workaround, not MCP altogether.
- **Detail: ACP doesn't insert a message mid-turn** (this is how the chat's words and a conversation's conclusion reach
  a thread). In ACP v1, which Codync speaks, the client can only cancel a turn
  (`session/cancel`) and send the next prompt after it ends
  (<https://agentclientprotocol.com/protocol/v1/prompt-turn>). Joining a running turn is Codync's own extension,
  `_session/steering` (`Capabilities::steering`), which its Claude and Codex adapters and omp offer. ACP v2, a preview,
  lets a prompt arrive during active work and leaves what that means to the agent
  (<https://agentclientprotocol.com/protocol/v2/prompt-lifecycle#prompts-during-active-work>); explicit steering has no
  specification yet. Any other agent reads the message when its turn ends (`steer.rs` leaves a thread's message
  queued rather than stop the turn).
- **Detail: who holds the stdio.** For Claude and Codex the host doesn't hold the agent's own stdio through ACP; it speaks ACP to Codync's
  own adapter, which holds the stdio of `claude -p --input-format stream-json` or `codex app-server` and speaks the
  native protocol ([native adapters](../architecture/native-adapters.md)). Steering is `send_user` to Claude Code and
  `turn/steer` to Codex.

## Where it is in the code

`host/src/chat/work/overlap.rs` (detection, started by `watch.rs` on each beat), `asks.rs` and `names.rs` (`send_message`, its words, the
`afterOverlap` count), `prompts.rs` (the chat's rule and the thread's rule), `host/src/agent/bot/launch.rs` (closing
Claude's session messaging for threads), `.gitattributes` (files the notice leaves out).
