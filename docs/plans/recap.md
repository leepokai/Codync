---
description: Read before you change when an idle conversation is summarized or started over, what a Recap holds, or how an agent opens an earlier message or step by its number.
status: building
updated: 2027-01-02
---

# One summary while idle, then Recap

## Goal

A conversation left alone is summarized at most once for the same work, and its agent never loses what was said or decided. Done when:

- an idle conversation already summarized isn't summarized again for little new content;
- a message that comes once the prompt cache is surely gone goes on in a new conversation that Codync put together from its own records (a *Recap*), without a model call and without the tool output;
- every number a Recap names opens: a message, a range of steps, or one step with all it returned;
- every app shows a fresh conversation as a capsule that opens in place.

## Decided

- 2027-01-02: A summarized conversation is summarized again while idle only once it holds 100,000 tokens more than after the last summary. Why: a summary of little new content loses detail and saves next to nothing.
- 2027-01-02: No separate rule for a long absence. Why: what a return costs depends on whether the cache is gone, not on the hours.
- 2027-01-02: Changes that wait for the opening (instructions, tools, memory) bring no summary by themselves. Why: the next reopening or Recap carries them along.
- 2027-01-02: Once the cache is surely gone, a Recap replaces reading the whole conversation again. Why: the provider charges the full price either way, and most of a long conversation is tool output.
- 2027-01-02: What was said, decided and ruled out is given outright. Only steps are folded to a number. Why: an agent looks up what it knows is missing, never what it doesn't know it lost.
- 2027-01-02: A provider that names no longest cache life counts as gone after 24 hours, for a Recap alone. Why: most that name one name that, and a guess has no place among the facts of `prompt_caches.json`.
- 2027-01-02: Codync writes one list of what a summary keeps, and a project's or the user's own goes first. Why: nobody should have to set it up.
- 2027-01-02: What a step was asked and returned is kept whole on the computer, as long as a thread is: the one exception to *no second archive of private conversations* in the [handoff plan](unified-handoff.md#not-doing). Why: an entry has only the start, and a test's verdict or an error stands at the end.
- 2027-01-02: *New session* is a boundary. A Recap never points before it, and reading back stops at it. One number or a word search still finds what is older, marked as such. Why: an agent mustn't take old instructions for current ones, and the user's history stays theirs to ask about.

## Parts

| Part | State | Pull request |
|---|---|---|
| A step's output and arguments, [kept whole](../features/context-and-memory/whole-step-texts.md) and deleted with it | built | #2022 |
| No idle summary for little new content, and no rule for a long absence | open | |
| One list of what a summary keeps, in every agent's request | open | |
| `search_history` opens a message, a range or a step by its number, and finds steps by their words | open | |
| The Recap, in place of the rollover's handoff | open | |
| The capsule in every app | open | |

A part adds no way to reach what a later one builds: until the fourth part, nothing reads the whole texts.

## Open decisions

None.

## Not doing

- What an agent receives when another takes over, and its `history/` bookmarks: [unified agent handoff](unified-handoff.md). Both use one way to build the text and one to check who may read.
- A setting for what a summary keeps, or for how long whole texts stay: a project's own instructions and *Delete old threads* decide.
- Searching inside tool output. A step is found by its title, command and files, and then read.
- Summarizing while a conversation is in use, and the user's own `/compact`: unchanged.
