---
description: Read when working on what happens to a running turn when the user picks another permission mode, on *Stop and apply now*, or to find which agents take a mode mid-turn.
---
# Switching modes mid-turn

What a mode is and how a bot's is chosen: [agent modes](marketplace.md#agent-modes). This page: a mode the user picks while a turn runs.

A mode is a permission boundary, so the one rule is that no client shows a mode as in effect while the turn works in another. The turn takes the new mode at once where its agent can; where it can't, the bot says which mode the turn still works in and that the picked one waits for the next turn, and the user can stop the turn to apply it now.

```
pick while a turn runs
 ├─ the agent takes it mid-turn ──────► in effect at once
 └─ it doesn't (or refuses, or never answers)
      ├─ the turn ends ───────────────► the next turn starts in the new mode
      └─ Stop and apply now ──────────► the turn stops and goes on in the new mode
```

## In the host

- `Actor::mode_changed` (`host/src/agent/bot/modes/waits.rs`) handles the pick: `Cmd::Reconfigure` calls it for the bot's own chat, for a thread that follows its bot, and for a thread whose own permissions changed. It works out where the new mode would have the session work (`aim`, over the same `modes/pick.rs` every turn's start uses), and switches the session where the agent can take it.
- The mode waits when the agent takes none mid-turn (`codync_agent::modes::reaches_running_turn`), refuses, or doesn't answer within 10 s, and when the pick crosses Antigravity's Turbo, which is a launch flag. An agent that never answered may work in either mode: the freer one is said.
- `Runtime::mode_waits` holds the mode the turn works in meanwhile. The bot's row then has its id as `runningMode`, with `modeWaits: {name, next}`; a task's row has it as `permissions.mode`, with `permissions.waits: {name, next}`. The name is the agent's own of the mode the turn works in, for one the clients' list lacks (Codex's Custom); `next` is the id of the mode that waits. `mode` stays the user's pick. It clears when the turn ends, when the agent takes the mode after all, or when the user picks the old one back.
- A turn the agent begins by itself (after background work) on a session still in the mode before switches first, as a running turn does.
- Under a [network ceiling](codync-network.md#ceilings-auto-and-ask) the turn stays in the mode the ceiling holds it to, whatever is picked, so nothing waits.
- What Codync asks for by itself (a dev server, a team change) follows the picked mode at once: that is Codync's own card, not the agent's.

A card already open when the mode changes stays for the user to answer, also when the new mode wouldn't have asked: Codync never answers for the agent.

A side session in a group or a conversation follows the same code. Its row isn't shown to the user, so nothing there says that a mode waits.

## Stop and apply now

`applyModeNow {botId, taskId?}` → `Cmd::ApplyMode` (`host/src/agent/bot/apply_mode.rs`). It does something only while a mode waits, and not during a compaction, which runs nothing a mode is about.

1. The agent's turn is cancelled as by Stop, its open cards with it. The turn stays open in the chat: no "Stopped.", and a thread's task goes on. If the host ends in between, the next one resumes the turn in the new mode.
2. Once the agent ended it, the same turn goes on in the same session in the new mode, told that the user changed the mode and didn't ask it to stop (`<codync_note kind="new_mode">`). Turbo's process starts again first and reopens the session.
3. If the agent had said and done nothing yet, its message goes out again instead: the agent may never have read it.

A turn that ended by itself just before the stop is simply done. If the user presses Stop while it winds down, it stops for good. If the session can't be reopened, the chat says so and the turn ends, rather than start over in a session that knows nothing of it.

## In the clients

A chat's and a thread's model panel, wherever it changes permissions, on every client:

- The permission control keeps the mode the turn works in (`runningMode`, `permissions.mode`) as the one in effect, by the agent's own name (`modeWaits.name`) where its list lacks it.
- A row on top (under a fallback's), with a clock: "Accept edits applies from the next turn" (`modeWaits.next`, named as the list has it) and **Stop and apply now**. The chip in the message box has the same clock meanwhile.
- Picking the running mode back sends it, though it is the one shown as selected: that ends the wait.
- Terminal UI: the line is in the chat's and the thread page's header, and `V` applies it; the thread page's `m` goes on from the mode picked last.
- The bot's Settings show the mode it is set to, as saved.

On the phones a thread's footer is a draft over its row: it changes from `permissions.picked` (the mode that waits, else the one it works in), so a pick isn't shown as in effect once the row says it waits (`ThreadModelChip`).

Events: `mode_switched_in_turn`, `mode_applied_now` ([analytics events](../reference/analytics-events.md)).

## Agents

The table comes with the check of each agent.
