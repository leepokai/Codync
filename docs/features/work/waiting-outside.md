---
description: Read when a thread's task ended while it waited for another thread, a CI run or a review.
---
# Waiting for something outside

A task ends when its thread's turn ends with nothing running: that turn's last message is the report, and what comes
after doesn't start it again. So a thread that waits for another thread's work or for something outside is asked to
keep a wait for it running in the background (`TASK_RULES` in `chat/work/prompts.rs`), which holds its task as any
[background work](../work.md#background-work-left-running) does. Guidance, not a check.

The answer to its own `send_message` needs no such wait: its task waits for that by itself.
