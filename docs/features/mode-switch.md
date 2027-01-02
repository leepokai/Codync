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

## Contents

- [In the host](#in-the-host)
- [Stop and apply now](#stop-and-apply-now)
- [In the clients](#in-the-clients)
- [Agents that keep a session's mode](#agents-that-keep-a-sessions-mode)
- [Agents](#agents)

## In the host

- `Actor::mode_changed` (`host/src/agent/bot/modes/waits.rs`) handles the pick: `Cmd::Reconfigure` calls it for the bot's own chat, for a thread that follows its bot, and for a thread whose own permissions changed. It works out where the new mode would have the session work (`aim`, over the same `modes/pick.rs` every turn's start uses), and switches the session where the agent can take it.
- The mode waits when the agent takes none mid-turn (`codync_agent::modes::reaches_running_turn`), refuses, or doesn't answer within 10 s, and when the pick crosses Antigravity's Turbo, which is a launch flag. On an agent that lists no modes nothing waits: Codync answers its requests by the pick. An agent that never answered may work in either mode: the freer one is said.
- `Runtime::mode_waits` holds the mode the turn works in meanwhile. The bot's row then has its id as `runningMode`, with `modeWaits: {name, next}`; a task's row has it as `permissions.mode`, with `permissions.waits: {name, next}`. The name is the agent's own of the mode the turn works in, for one the clients' list lacks (Codex's Custom); `next` is the id of the mode that waits. `mode` stays the user's pick. It clears when the turn ends, when the agent takes the mode after all, or when the user picks the old one back. Picked back on an agent whose running turn takes modes, the old one is asked for again (`Actor::keep_mode`), so that the one that waited doesn't reach the turn later. An agent that leaves the bot's mode by itself (Claude Code leaving Plan) makes nothing wait: the next turn stays where the agent went.
- A turn the agent begins by itself (after background work, or towards a goal) on a session still in the mode before switches first, as a running turn does.
- A turn that outlives its host keeps waiting: the next host switches it, or says again that the mode waits (`agent/bot/adopt.rs`).
- Under a [network ceiling](codync-network.md#ceilings-auto-and-ask) the turn stays in the mode the ceiling holds it to, whatever is picked, so nothing waits.
- What Codync asks for by itself (a dev server, a team change) follows the picked mode at once: that is Codync's own card, not the agent's.

A card already open when the mode changes stays for the user to answer, also when the new mode wouldn't have asked: Codync never answers for the agent.

A side session in a group or a conversation follows the same code. Its row isn't shown to the user, so nothing there says that a mode waits.

### Codex

Codex changes one thing of a running turn: who reviews what it asks (`turn/settings/update`, from 0.170), which is all that Default and Auto review differ in. A step (one answer of the model with the tools it calls) keeps the reviewer it began with, so the next one takes the new reviewer, and a subagent may keep the old one. Every other pair differs in the sandbox or in whether it asks, so it waits for the next turn, as every switch does on an older Codex.

- **Default → Auto review** is in effect at once. Until the step under way ends, Codex may still ask the user: more careful than shown, never less.
- **Auto review → Default** is asked of Codex too, which asks the user from its next step, but it is said to wait for the next turn. Codex tells no client when a step begins or who reviews it, and one step can ask the model more than once, so its answers don't show it either: only the turn's end proves that nothing is reviewed for the user any more. *Stop and apply now* is the way to be sure at once.

The adapter answers a switch the running turn surely has only later with `errorKind` `mode_next_turn`, which the host takes as waiting rather than as a failure (`native/codex/session/mid_turn.rs`).

Limits:

- A mode picked while the turn is still starting, before Codex gave its id, waits for the next turn.
- A Codex older than 0.170 was checked only as a scripted `app-server` that refuses the request.
- Not verified on a real Codex: Auto review picked back while Default waits.

## Stop and apply now

`applyModeNow {botId, taskId?}` → `Cmd::ApplyMode` (`host/src/agent/bot/apply_mode.rs`; `go_on.rs` stops the turn and goes on with it, as for [an agent started again](chat-messages/silent-turns.md#the-ways-out)). It does something only while a mode waits, and not during a compaction, which runs nothing a mode is about.

1. The agent's turn is cancelled as by Stop, its open cards with it. The turn stays open in the chat: no "Stopped.", and a thread's task goes on. If the host ends in between, the next one resumes the turn in the new mode.
2. Once the agent ended it, the same turn goes on in the same session in the new mode, told that the user changed the mode and didn't ask it to stop (`<codync_note kind="new_mode">`). Turbo's process starts again first and reopens the session. What it did before the stop is kept for an agent of the chain that takes the turn over later.
3. If the agent had said and done nothing yet, its message goes out again instead: the agent may never have read it. Not in a turn that already went on once this way, whose message was worked on.

A turn that ended by itself just before the stop is simply done. If the user presses Stop while it winds down, it stops for good. If the session can't be reopened, the chat says so and the turn ends, rather than start over in a session that knows nothing of it.

## In the clients

A chat's and a thread's model panel, wherever it changes permissions, on every client:

- The permission control keeps the mode the turn works in (`runningMode`, `permissions.mode`) as the one in effect, by the agent's own name (`modeWaits.name`) where its list lacks it.
- A row on top (under a fallback's), with a clock: "Accept edits applies from the next turn" (`modeWaits.next`, named as the list has it) and **Stop and apply now**. The chip in the message box has the same clock meanwhile.
- Picking the running mode back sends it, though it is the one shown as selected: that ends the wait.
- Terminal UI: the line is in the chat's and the thread page's header, and `V` applies it; the thread page's `m` goes on from the mode picked last.
- The bot's Settings show the mode it is set to, as saved.

On the phones a thread's footer is a draft over its row: it changes from `permissions.picked` (the mode that waits, else the one it works in), so a pick isn't shown as in effect once the row says it waits (`ThreadModelChip`).

Code: desktop `views/bots/mode-menu.ts` and `ModelPicker.tsx`; iPhone `WaitingMode` (`CodyncUI/Chat/RunChip.swift`); Android `WaitingMode` and `ModeWaitsRow` (`FallbackStatus.kt`); terminal `host/src/tui/app/apply_mode.rs` and `App::turn_mode_shown` (`permissions.rs`).

Differences and limits:

- After **Stop and apply now** the panel closes on the desktop and Android, and stays open on the iPhone, as after Switch back.
- The terminal's header is one line, so a window of about 130 columns cuts the end of "applies from the next turn"; the key hint `V stop and apply now` still says it.
- An app from before `modeWaits` shows the mode the turn works in and nothing about the one that waits, so a pick seems to go back until that app is updated.
- The shared [picture story](../guides/ui-screenshots.md) has no waiting mode (`modeWaits` is null throughout `ui-story.json`), so the desktop's and phones' text-fit checks don't measure this row; the terminal's own story has a screen of it. Check the row by eye when its words change.

Events: `mode_switched_in_turn`, `mode_applied_now` ([analytics events](../reference/analytics-events.md)).

## Agents that keep a session's mode

A Cline session works for good in the mode its first prompt began in, whatever it answers later ([cline](../upstream-agents/cline.md)). `modes::fixed_at_first_prompt` names such agents. The host sends their sessions no switch it would have to disbelieve, so the mode it says is the one the session works in, and before a turn that is to work in another (`Actor::leave_fixed_mode`, also under a ceiling) it lets the session go. The turn opens a new one, told the chat so far as after a change of folder or model ([the handover ledger](agent-fallback.md#the-handover-ledger), `Change::Mode`). *Stop and apply now* sends the turn's messages again in that session with what was already done (`Actor::hand_to_new_session`). What only the old session held, such as the text of files it read, is read again. A turn with no message of the user's to send again ends and says so.

## Agents

Whether a switch reaches the running turn, as each real agent did it in the upstream check's `mode-switch` scenario on 2026-12-28 (`tools/agent-upstream/scenarios.mjs`, `gh workflow run agent-upstream.yml -f scenario=mode-switch`; [real agents](../guides/test-stack/real-agents.md)). The scenario switches while a command runs, compares what the turn does with its next one to what the host says of it, then checks that the next turn, and the same turn after *Stop and apply now*, work in the new mode and still know the work so far.

| Agent | Running turn | Seen |
|---|---|---|
| Claude Code | at once | Manual, Accept edits, Plan and Bypass; not Auto, whose judge the scripted model can't be |
| GitHub Copilot 1.0.129, Qwen Code 0.32.0 | at once | every pair with another outcome, both ways |
| Gemini CLI 0.74.1, Kimi Code | at once | default and YOLO both ways; Gemini into Plan too |
| Antigravity (`agy` and the 1.6.2 registry build) | at once, but [Turbo](marketplace.md#agent-modes) at the next turn | default and Accept edits both ways |
| OpenCode 2.6.7, oh-my-pi | at once | build (default) and Plan both ways |
| Pi, Grok Build, DeepSeek Harness | at once | Codync's own *Ask me* and *Approve automatically*, which the host answers by; any other agent that lists no modes works the same way in the host, not run in the scenario |
| Codex | Default to Auto review at once; back, it asks from its next step and is said to wait for the next turn; any other pair at the next turn ([Codex](#codex)) | Default and Auto review both ways, Read-only with Auto review and with Full access both ways |
| Hermes, Kilo 7.8.32 | next turn | each keeps its turn as it began |
| Cline 3.0.77 | next turn | it answers a switch without using it, in later turns too: the host [opens a new session](#agents-that-keep-a-sessions-mode) |
| Goose 1.64.0 | next turn | not told apart: both modes it offers ask |
| Every other agent and custom command that lists modes | next turn | not checked: Cursor, Amp, Devin, Junie, Cortex Code, CodeBuddy and the rest aren't in that scenario |

An agent goes into `TAKE_MODE_MID_TURN` (`host/crates/agent/src/modes.rs`) only once the scenario saw it, so an unchecked one is said to wait: at worst it is already in the new mode.
