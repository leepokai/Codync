---
description: Read before you add protection to requests from other computers. What is left after the `auto` and `ask` levels.
status: building
updated: 2026-12-28
---
# Requests from other computers: what's left

## Goal

A computer someone else can run code on can ask the bots here for help, and what it writes makes them do no more than the user allowed. Reached when every way its words reach an agent here is held to the level of its rule, and the rest is said plainly in [the risks](../reference/network-request-risks.md).

The levels are built: a network rule is `allow`, `auto`, `ask` or `deny`, and `auto` and `ask` are ceilings on how a bot works on that sender's text ([ceilings](../features/codync-network.md#ceilings-auto-and-ask)).

## Decided

- 2026-11-16: A computer no rule matches gets `auto`; the computers already in a network kept `allow`, with a rule each. Why: not recorded.
- 2026-11-29: The cloud assistant's level is a row of the one access table, not a setting beside its switch. Why: who may do what was spread over too many settings ([cloud assistant addresses](cloud-assistant-addresses.md#decided)).
- 2026-12-18: A request runs in a side session of its conversation, which is always a fork of the bot's chat, at every level. This replaces "fresh, never a fork" in package 1. Why: the shared prefix keeps the prompt cache warm, and a less-trusted computer may hear of the chat.
- 2026-12-26: Cloud computers aren't held to `ask` at most. The apps remind the user who runs a cloud computer before its bot gets files, shell or the screen ([cloud computers](../features/remote-computers/cloud-computers.md)); its messages follow the same rules as any computer's. Why: not recorded.

## Parts

| Part | State | Pull request |
|---|---|---|
| The levels `auto` and `ask`, `auto` by default | built | `7c3acaca9f`, `9ff9b905e3` |
| 1. A session per sender: the conversation's side session | built | #1247 |
| 2. Ask for a level when a computer is added | open | |
| 3. Cloud computers never above `ask` (a reminder instead, #1671) | dropped | |
| 4. The cloud assistant's level | built | #710 |
| 5. Less in a turn under a ceiling: no dev server | built | `7c3acaca9f` |
| 5. The rest: no computer use, a card declined after 10 minutes, who asked on the card | open | |
| 6. A ceiling that outlives its turn, over a host restart too | built | #1247 |

## Open decisions

- 7, an agent with no modes: it takes no turn under a ceiling, so it can't read an answer from a computer under `ask`, `auto` or `deny` either. Whether such an answer should run with every request on a card instead. No recommendation yet.

## Not doing

- "Forget this conversation" from package 1: not taken up when the side sessions were built.
- Stopping a bot from reading what its agent can read and sending it back: no level does that, only a folder the bot can't read outside of ([sandbox](codync-sandbox.md)).

## Why more (2026-11-15)

A turn under a ceiling works no more freely than its level and can only read and answer the user with the host's
tools, but an answer (or a request to a bot that keeps them in its chat) ran in the main session itself then:

- It sees the conversation the user had with that bot, so a sender can ask for what was said there.
- An answer's text stays in the main session, where it can act in a later turn of the user's own.
- It can read what the agent can read and send it back in its reply. A session of its own doesn't change that; only
  a folder the bot can't read outside of would.

That matters for a computer someone else can run code on: a cloud computer (its provider and anyone with its key),
or a server shared with others.

## Packages, in order (2026-11-15)

As they were planned; what became of each is in [parts](#parts).

1. **A session per sender.** A request under a ceiling runs in a session of its own, slot
   `peer-<network>-<computer>-<agent>` (`Actor::slot`, next to a routine run's `routine-<run>`), kept in kv so a
   restart resumes it and closed when unused like any session. Fresh, never a fork of the main one, as a request's
   task already starts: a fork would carry the user's conversation along. It lasts across that sender's requests, so "now
   the second half" works. The conversation with that peer gets "Forget this conversation". Answers to this
   computer's own requests stay in the main session: the turn that works on the task has to read them.
2. **A level when a computer is added.** A computer no rule matches gets `auto` now, and the computers already in a
   network kept `allow` with a rule each. The desktop app and the terminal could still ask "What may this computer's
   bots do here?" when they make the invite, and save the answer as a rule `<level> *@<computer> → *`.
3. **Cloud computers never above `ask`: not planned.** The maintainer chose a warning instead (2026-12-26), where a cloud
   computer's bot gets files, shell or the screen
   ([built](../features/remote-computers/cloud-computers.md)); its messages follow the same rules as any computer's.
4. **The cloud assistant's level.** One setting per computer beside its switch (`setAssistants {level}`), `ask` by
   default; a letter from `cloud-assistant@<computer>` takes the stricter of it and its computer's rule.
   Proposed instead as rows of one access table per computer: [cloud assistant addresses](cloud-assistant-addresses/access-table.md#3-permissions-one-table).
5. **Less in a turn under a ceiling:** no computer use, no `start_dev_server`; an unanswered card declined after 10
   minutes with the sender told; "who asked" on the approval card.
6. **A ceiling that outlives its turn.** It stands until the next thing in the bot's queue and isn't kept across a
   host restart (a reply turn under one isn't resumed). Work a background subagent goes on with after that is
   answered as the bot is set. Tie the ceiling to the session (package 1) instead of the queue.
7. **An agent with no modes.** It takes no turn under a ceiling, so it also can't read an answer from a computer
   under `ask`, `auto` or `deny`. Decide whether such an answer should run with every request on a card instead.

## Questions since answered

- **Rules name a computer by its roster name.** Whether that can change without this computer's user doing it, so that a rule should hold the endpoint id instead: a name isn't given again after its computer was removed (`Roster::free_name`), so rules stay by name.
- **The queue.** A request waiting on a card held the bot's queue, so the user's own messages waited behind it. A side session has a queue of its own, so they no longer do ([conversations](../features/conversations.md)).
