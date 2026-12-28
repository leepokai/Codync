---
description: Read when you change the line an answered approval folds to, its words and endings, or how neighbouring requests fold into "Ran N commands".
---
# Answered requests

An answered [approval card](approval-cards.md) folds to one quiet line (`requests.ts`, `RequestLine.swift`, `RequestLine.kt`, the terminal's `view/requests.rs`).

## The line

What it did, the lines a change adds and removes, and how it ended, only when that isn't "allowed once and done": **Failed**, **Denied**, **Never allowed**, **Always allowed**, **Allowed for this conversation**, **Cancelled**, **Expired**, **Asked again below**.

- **What it did** is the tool's [title](../chat-messages.md#tool-calls), else the card's `summary`, which the host writes when it asks (`host/src/agent/bot/request_summary.rs`). A card from before `summary` keeps its title.
  - `phrase`: a sentence from the files a change touches (**Edit notes.md**), or the page or file it reads.
  - `note`: the agent's own words for the call (Claude Code's `description` of a command, Antigravity's `toolSummary`). Any other tool's `description` is what it is asked to write, so it stays an argument.
  - `code`: the command, shortened.
- **Failed**: when the call it allowed fails, the host adds `failed` and the end of its whole output (`error`), which the step itself may have cut, to the card.

It has no fill: its mark, what it did in `secondary` (a command in the mono face), a change's line counts, then the ending: failed in `danger`, denied in `text`, any other in `tertiary`. Its words give way first, never the ending or the chevron. Keep request lines left-aligned and center each conversation capsule between them. Keep the spacing even.

## Neighbours fold

Requests with nothing between them are one line, **Ran 4 commands** (**Used 4 tools** when any wasn't a command), with how many failed, were denied, always allowed, cancelled or expired after it. Only requests that ran count as ran.

Anything else in the chat, a conversation's capsule too, ends the group, so the chat's order is never changed.

## Opened

A request shows the command (with a copy button) or the change once, the error when it failed, then how it was answered, when and where; **Details** has its other arguments and, on the desktop, what the call returned. A group opens to each one's own line. In the terminal a click, or `o` on the picked line, opens everything at once. `requests_opened` counts it.
