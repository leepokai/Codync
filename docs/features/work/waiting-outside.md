---
description: Read when a thread waits for a reply, workflow or CI, loses its place under Threads at once, or needs to resume when all places are taken.
---
# When a waiting thread frees a place

A bot can have more unfinished tasks than places under **Threads at once**. A thread that only
waits for a reply keeps its task and conversation but frees its place immediately. There is no
idle timer. The host checks what can still run and whether it expects a result for that thread.

| What the bot's thread is doing | Does it keep its place? |
| --- | --- |
| Finished its turn after asking the main chat, another bot or a sibling thread a question | No, if the reply is all it awaits |
| Finished its turn with a workflow result registered to come back to it | No, under the same conditions |
| Asked a question and kept working on a second step | Yes, until that work ends |
| Running `gh pr checks --watch` or `sleep 60` | Yes, even with no output |
| Waiting for the user to approve, choose or sign in | Yes, so the answer can continue the task immediately |

## How the host decides

For a working task with a thread, [`dispatch::only_waits`](../../../host/src/chat/work/dispatch.rs)
requires all five conditions together.

1. No running turn or agent background work makes the thread busy (`thread_state`).
2. The thread has no pending request for the user (`tasks::thread_asks_user`, including a pending resend under **Needs you**).
3. The host has no interrupted turn to resume (`agent::bot::resumable`).
4. No queued user message awaits its turn (`thread::unheard`).
5. [`rounds::waits`](../../../host/src/chat/rounds/ask.rs) finds an open question naming this thread as
   the waiter, a workflow return addressed to it, or an unread team result due to wake it that delivery
   has yet to pick up. The last case covers the gap between receiving a reply and handing it to the thread.

The [store](../../../host/src/store/rounds.rs) tracks open questions and workflow returns.
A statement like “I'll wait for CI” creates neither. For an external check or review with no registered
reply, the thread needs to keep a [background wait](../work.md#background-work-left-running) running.
The task prompt asks it to do so. If the turn finishes with nothing left to run or receive, its last
message becomes the report. A later external update alone cannot restart that finished task.

## What changes when the answer arrives

With a limit of one, thread A can ask a question and finish its turn. Its task stays **Working**
with `seat: false`, so B can start. In **Threads**, A moves to the dashed group on desktop and phones
(below a gap in the terminal). This group also includes threads that never count, such as those
started by the user. The group alone cannot tell you why a thread is there.

If a place is free when the answer arrives, A continues in the same thread. If B still holds the only
place, `dispatch::back_in_line` moves A to the front of the queue (`Waiting`, `paused: true`,
`work_waits_for_seat`). B keeps running. When a place opens, A picks up where it left off.
A routine run follows the same rule and its time limit keeps counting.
