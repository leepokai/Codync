---
description: Read when you change what an approval card shows while it waits, how its request is cut or hidden, or where a call's output appears.
---
# Approval cards

What a card that waits for an answer shows. The line it folds to once answered: [answered requests](answered-requests.md). Its look: [cards that ask](../../design/visual-language.md).

## The whole request

The card shows the command, each file's patch and the arguments, with [credentials hidden](../chat-messages.md#tool-calls) but nothing else shortened (`host/src/agent/bot/approval_request.rs`; a part the agent put only on the running call is taken from there).

- **On the wire**: `arguments` holds them, without what the card's command and changes already say; `input` stays the shortened one a step has, for older apps. What the request's own text (`detail`) says too shows once, where older apps read it: in the arguments of a call with a label, in the text of any other.
- **The one limit** is 64 KB a part (`MAX_CARD`). Past it the part ends in how many lines or characters are left out, and `approval_cut` is sent. A step's own output and patches stay cut at 6,000 bytes, and say so.
- **Clients cut nothing.** Each part is as tall as its words, wrapped, up to 320 points, then scrolls inside the card with **Scroll to see all of it** under it (`WholeBox` on the desktop, iOS and Android). The terminal draws the card in full, with a line over the answers that counts what is above.
- **The agent's own words** for the call are its claim, not the request: they come last, as **Agent’s note: …**. The host moves them from the arguments to `detail`, whole, for apps that don't know the note.

## The call's output

A card carries the id of the call it asks about (`toolCallId`), whose tool entry holds what the call returned.

- On the desktop an answered card's **Details** has that output too (`LivePermission` in `ChatRows.tsx`, which looks among the entries of the card's own chat: a [thread](../work.md#approvals)'s card shows no output, as its calls are in the thread's transcript).
- The other clients' answered cards show the request, and the error of a failed one; there the output is only in the steps, so only while the turn runs.
- Codex asks about an MCP call without naming it, so its adapter puts the card on the running call that fits ([Codex](../../upstream-agents/codex.md)). When no running call of that tool is still without a card, or several are and none has the request's arguments, the card stands alone and never shows the output.
