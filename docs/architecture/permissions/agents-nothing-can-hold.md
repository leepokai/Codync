---
description: Read before changing what a bot may write to a coding agent's session or a cloud assistant, or when such a message is refused, or a chat hears of that talk late, twice or never.
---
# Agents nothing can hold

A coding agent's session, here or on another computer, and a cloud assistant act as their own app lets them. Codync can't
hold either to a [level](../permissions.md#message-levels), so what a bot writes to one by itself carries nobody's held
words. The agent's own words are the exception: it knows them already. So a bot asks such an agent on about its answer as it
asks another bot.

## What may go

`conversation::carried_to` gives the level a message to such an agent goes at: the strictest of the words its turn
handles that aren't that agent's. Below Allow it doesn't go. To an agent here the call says so (`remote::to_mailbox`); a
letter carries the level, and the agent's computer refuses it (`remote::message`).

- **What a turn handles** (`Rounds::handled`): all that holds its round, what its prompt reads of earlier rounds, and what
  the rules hold on its page now, each by [whose words it is](answers-between-computers.md#what-an-answer-carries). So
  somebody else's held words stop such messages for the rest of the round, from a turn that brings none itself too. The
  user's words never do, nor what any bot said freely.
- **The next round may ask on again.** Of others' held words from earlier rounds, a turn on such an agent's page is only
  told that they are there (`opening::Past`). One the user's message started reads them, so they count in its round too:
  where its session was only told so before, it is told all of the page again (`SideState::left_out`).
- **Whose words they are**: the agent's own are those said on a page it is the other side of, whatever address it had then.
  An agent on this computer has two pages with a bot, for what each of them asked. Words that a bot passes on, asks with or
  answers with stay whoever said them, however many pages they cross (`conversation::carries`).
- **This computer's own row** is no part of it, here or in anything else a turn sends on (`Hold::row`): it says how far the
  user's own bots and threads take each other's words, not whose words may go where.
- **Only a fork's turn on a page tells them apart.** A chat, a thread and a group's fork send on every level they are held
  to.
- What the fork can read it may also write to that agent, as in an answer it gives it. As in every held turn, its prompt
  says to send no keys or sign-in files (`team::caution`).

By default nothing ends such a talk, as between bots. The agent has no limit of its own, so the **Limit conversation
rounds** of the bot that asks [counts](../../features/bot-collaboration.md#limits), once it is on
(`remote::hops_to_agent`).

## When the chat hears of it

What a bot's chat asked may come back held. Its fork reads that answer, and the chat is owed it
([conclusions](../../features/conversations.md#conclusions)). When the fork asks on about it, the chat hears both answers
at once: when the second is there, or can't come any more (`ForHome::AskedOn`). No round waits for that, since such an
agent reads its mail when it does: the next one takes along what is owed (`SideState::owed`).

- What the fork hands on with `report_conclusion` goes home as its round ends, in place of that round's answers.
- Only what it asked on about waits: the last answer it read for its chat in a round, when it asks anyone anything after
  that (`SideState::asks_on`). Another answer, or a report on work, goes home as its round ends, and Stop brings home all
  that is owed by then.

`bot_message_held` counts what went back to such an agent and what was refused.
