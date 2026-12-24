---
description: Read when a side session's conclusion reaches its bot's chat too late, twice or not at all while the thread still works.
---
# A conclusion while the thread works

What a bot's side session submits with `report_conclusion` in its conversation with a thread goes to the bot's chat as
that side's turn ends (`conclusion::settle`), though the thread works on: its report can be hours away. Until 2.65.0 it
waited for the report. The rest is as for every [conclusion](../conversations.md#conclusions).

- **It waits** while another question is open there, a card waits there or a side session's turn runs; the thread's own
  turn doesn't hold it. A report that comes before that side's turn ends takes it along. `conversation_settled` says
  `waited_for_report: true` when it came home only with the report.
- **Once.** The thread's report doesn't bring it again, nor does its stop or a host restart. What the side submits in a
  later turn is a new conclusion.
- **The exchange goes on.** The thread's next question, and its report, reach the same side session, which knows what it
  answered before. The exchange ends as the thread's work does (`Delivery::Ahead`).
- **It has a card of its own** on the conversation's page, under the message it came after; what the report's turn
  submits gets another. So such an exchange can have more than one [card](../conversations.md#conclusion-cards), and the
  chat a [capsule](../conversations.md#what-the-capsule-says) for each: the work's own (**Done** once it ends), then the
  report's (**Settled**). Its topic names the conversation's tab from then on.
- **Only the bot's chat gets it.** The thread's answers went to it already.
- **What wasn't submitted waits for the report.** A side that submits nothing doesn't wake its chat.

## What a side is told

`conclusion::ask`: what the user should know goes into `report_conclusion`, because `send_message` to `user` from a side
session posts on the conversation's page, which the user most likely doesn't have open. It submits only what the user or
its chat needs now, since each submission is a turn of that chat, and leaves the rest to the thread's report. Guidance,
not a check.
