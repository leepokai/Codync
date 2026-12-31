---
description: Read before you change an approval card of Codync's own (a dev server, a team change, a workflow, another computer's request), or when a card is lost, doubled or runs twice over a host restart.
---
# Stored actions: approval cards that outlive the host

## Contents

- [How an action moves](#how-an-action-moves)
- [What a restart does to each card](#what-a-restart-does-to-each-card)
- [At the edges](#at-the-edges)

## How an action moves

An approval card of Codync's own is a row (`host/src/store/actions.rs`, `host/src/actions/`):

```
actions(id TEXT PRIMARY KEY, bot TEXT, call TEXT UNIQUE, kind TEXT, version INTEGER, payload TEXT, access TEXT,
        state TEXT, card TEXT, result TEXT, created INTEGER, updated INTEGER, deadline INTEGER)
```

- **State machine:** `pending → approved → executing → done`, or `pending → denied`, or `pending → expired`, or
  `approved | executing → failed` (`pending → failed` only when its card can't be posted). Each transition is one
  `UPDATE … WHERE state = <from>`, in the same transaction
  as the card entry it changes, so two hosts (or a double tap) can't both move it.
- **Which actions.** Codync's own approvals: starting a dev server, a team change (`create_bot`, `update_bot`), and a
  workflow's save, create or run. Only the workflow canvas chat always asks for a save or run. Two
  kinds come from another computer, a grant for its bot and a bot for its group (`Kind::is_elsewheres`): no turn here asked for them, so none
  ending takes them back.
- **Ask, then wait.** `actions::ask` checks the gate (`Ceilings::own_action` for a bot's own actions). When a card is needed, it inserts the row
  with the turn's held level (`hub.ceilings.held(bot).access()`, its word only), has the bot's actor post the card
  (`data.action` names the row), and waits on the row. `call` is a key the bridge makes fresh for each tool call (a
  random UUID, never the MCP request id, which each connection numbers on its own). A call retried with its key finds
  its row **before** the gate runs again: ceilings are memory, so a recomputed gate could say the mode asks nothing.
- **A press goes to the row, not the actor.** `side::cards::press` sends a card with `action` to `actions::press`:
  compare-and-set, then the waiters are woken. It works after a restart, when no actor holds the card.
- **The bridge waits across a restart.** The `codync-host mcp` bridge sends `callId` with every tool call. When the
  answer breaks off after the request went out, it asks `awaitAction {callId}` (which waits through a host that isn't
  listening yet, as `host_call` does; one still starting holds it until its API is ready, `api::startup`) and returns
  the row's result. Only when no row has that key does it fall back to the unanswered text
  (`mcp/unanswered.rs`, #1195). `awaitAction` only reads, and only the row's own bot may read it.
- **Executing what was approved: prepare, approve, execute(payload).** The handler's locals die with a host, so each
  kind's payload carries everything its execution needs, and the result goes into the row; the live call and a
  restored one read the same result. Execution starts on the press, not in the waiting handler.
  - **Ids come before the card.** A new bot's id (`with_defaults`), a workflow run's request key (the action id;
    `run::start` returns the existing run for a key it has seen).
  - **A host finding `executing`** checks the effect where it can: the dev server for that folder and command
    running (`dev_servers::check_start`), the new bot present, the run with that key; a grant or a group's bot is simply set again. An `update_bot` or a
    workflow's save can't be checked, so it ends `failed`, even when it finished, with
    "interrupted by a host restart; check before retrying" ([why](../../plans/host-handoff-state.md#decided)).
  - **Stale approvals** reuse the checks each kind already has, kept in the payload: the team's `Seen` and roster
    (`chat/manage/writes.rs`), what a new bot takes over from its manager (`handedOn`), a workflow's `baseRevision`. A changed target ends `failed` saying what changed
    ([why](../../plans/host-handoff-state.md#decided)).
- **Deadline.** The row's `deadline` is wall-clock time, 270 s (`APPROVAL_TIMEOUT`, under Codex's 300 s call limit)
  from the call's start, and stays that across a restart. When it passes with the row `pending`, the row and its card
  expire and the call says so. A request from another computer has no call to answer: it waits 24 hours, over any
  restart. A turn that ends expires its bot's pending rows too, and one the user stops denies them.
- **The level is stored, never re-derived.** A row whose `access` word can't be read fails instead of running. A
  restart never approves anything: only the user's press moves a row to `approved`.
- **The agent's own permission requests and questions** stay with the shim, which sends them again to the next host
  (they are not rows: the shim already holds the request, and storing it would be a second copy). The cards the leaving
  host records (`Kept::cards`) stay `pending` at start; when the shim sends a request again, the new host matches it to
  its card by its JSON-RPC id and `toolCallId` (a question: by its params) and binds it, **before** the bot's mode
  or ceiling may answer it, so no new card appears and no request is approved by itself. A card no request comes back for once the
  take-over is done, or a take-over that fails, expires with the reason.
- **`request_decision` cards** have no live caller (the call returns at once), so they aren't expired at start:
  the bot's actor takes back its open card from the chat when it starts (`open_card`), and a press answers it as its
  next message. A plan-start card is answered by the host alone (`plan::start::answer`), so it stays open too.

## What a restart does to each card

The shim keeps an agent through a crash too, and the next host takes it over from its actor row, so a
SIGKILL whose take-over works does what the first column says. The last column is a crash whose take-over fails (no
row, an unreadable one, or no host back within 10 minutes): the agent is stopped and its card has nobody waiting.

| Card or action state | Restart or crash, agent kept | Clean restart, take-over fails | Crash, take-over fails |
| --- | --- | --- | --- |
| Codync approval `pending` | stays open; the bridge's `awaitAction` gets the answer | expires: "the host restarted and the call ended"; one from another computer stays open | same |
| Codync approval `approved` (not run yet) | runs once; the bridge gets the result | runs once; the result stays in the row | runs once |
| Codync approval `executing` | checked by its key: `done`, or `failed` "interrupted by a host restart; check before retrying" | same | same |
| Agent's permission request | the same card stays open and is bound to the re-sent request | expires | expires |
| Agent's question (elicitation) | the same card stays open and is bound | expires | expires |
| `request_decision` | stays open; a press is the bot's next message | same | same |
| Plan-start card | stays open | same | same |
| A thread's card (in its bot's chat) | as its kind above; a press reaches the thread or its row | as its kind | as its kind |

## At the edges

- A call the agent cancels (its MCP server drops it) still expires its card, as before: a guard expires the row
  when the waiting call is dropped, unless the host is stopping (`Hub::is_stopping`; a clean stop ends the process
  without dropping its handlers anyway), so a kept agent's card survives.
- The actor writes the card's id into the row before the call hears of it, so an expiry in between closes the card.
  It links only a row still `pending` (`actions::link_card`), or one whose card the user pressed before the link (the
  card shows first; the press links it in the same transaction): a card whose call was dropped while it went up is
  closed as expired, and an expiry that read its row before the link closes the card it then finds. A host killed
  before that close leaves the card open on an ended action: the next start closes it.
- The bridge asks `awaitAction` whether the answer breaks off before the response arrives or partway through its
  body.
- A turn that ends expires its bot's pending rows; an actor that stops without keeping its agent expires them as
  "the host restarted"; a failed or unclaimed take-over does the same.
- Approved and executing actions found at start are read before a press can move any (`actions::restore`) and run
  once the bots' actors are up (`Resume::run`), each after what it reads is loaded: a dev server's for the saved
  servers (`DevServers::restored`), which come back in the background after `Hub::start`.
- A row whose payload `version` this host doesn't know fails rather than runs.
- A failure nobody waits on any more (a restored run) leaves an error notice where its card is.
- A press on a kept card before its request comes back is held and given to it as it binds (the first press
  stands; a question's choice is checked first); a user message typed where a kept question waits, after its card,
  answers it as it binds. A held press goes with its card when no request comes back.
- A thread no actor starts for at host start (its task cut off, or ended) can't take a press, so its
  `request_decision` cards expire there (`decision::expire_idle`); a task started again asks on a new card.
