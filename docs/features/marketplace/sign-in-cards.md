---
description: Read when you change when an agent's sign-in card appears, completes or goes by itself, or when a bot keeps needing the user for a sign-in nobody waits for.
---

# Agent sign-in cards

Part of [Extensions and agent setup](../marketplace.md).

The card asks the user to sign in to an agent (`connectionRequest` kind `agent`, `host/src/market/agent_sign_in.rs`). A chat gets it when a new bot's agent isn't signed in, and when a turn stops at an agent that isn't, or [moves past one](../agent-fallback.md#when-the-bot-moves-on-fallbackreason). A task's goes to [its bot's chat](../work.md#fallbacks-and-sign-in). It holds the messages no agent answered, unless [a limit's reset](../agent-fallback.md#carrying-the-turn-over) sends them again by itself, and its bot [needs the user](../../design/notification-dots.md#cards-that-wait-on-you) as long as it waits.

It ends in one of two ways:

- **Completed**, once its login is signed in, wherever that was done. The messages it holds go out again.
- **Cancelled**, once nobody needs that sign-in. No app has a button for it, so the host finds these cards (`agent_sign_in/unneeded.rs`).

## Who needs the sign-in

A card is needed as long as one of these is true:

- **A message it holds still goes out** once the user has signed in: one written in a bot's chat for a day, a task's as long as its thread works on it. A change of the bot's agents keeps no card for that: its messages go out to the new agent at once.
- **Whoever it asks for runs its login**:

  | The card | Whose agents count |
  |---|---|
  | In a bot's own chat | The bot's: its own agent and its fallbacks |
  | For a thread's task | Those the bot's threads start on ([Thread settings](../work.md#thread-settings)), and the thread's own while it is at work |
  | In a plan thread, or for a thread without a bot | The thread's own, while it is at work |
  | For a [workflow](../workflows.md)'s one-off agent (`agent()` without a bot) | Those its starter's threads start on, and its own while its step runs |
  | In a group | The bot's, as long as it is in the group |

  For a fallback this holds only until an agent above it answers a turn. That the agent above could try again isn't enough: one that comes back only to fail would take the card away and bring it back each time.

A [routine that waits for a login](../routines.md#failed-runs-routinesretryrs) goes by the same rule, so it doesn't wait for a sign-in whose card is gone, and its card stays as long as it waits. As the host starts, both go for a fallback once its runs would start above it.

## When a card goes

`stale_sign_in_card` counts them, with the cause as its `stage`:

| `stage` | What happened |
|---|---|
| `switched` | The bot's agents changed, in its settings or its chat's model panel. The cards go for each login it no longer runs, and, moved to another agent or login, for its fallbacks too, the agent it left among them. The messages they held go out again to the agent it runs on now. Any other change of its settings also takes a card nobody needs, such as an ended task's, and counts here |
| `recovered` | An agent above the fallback it is for answered a turn, or wasn't resting as the host started |
| `over` | Its thread's task ended, or its bot left the group. A look every ten minutes finds it; an ended task's may go sooner, with the next turn its bot answers |
| `left` | Nobody needed it any more as the host started: what versions before 2.67.1 left ([#1861](https://github.com/leepokai/Codync/issues/1861)), and now and then a task that ended just before the host stopped |
| `answered` | The bot answered with its own chat's card for another login still there: [#1118](https://github.com/leepokai/Codync/issues/1118), fixed in 2.64.3 |

## Limits

- A card nobody needs any more can stay for up to ten minutes after its task ended. One for a login the bot's threads still start on isn't such a card: it stays, as the next task needs that sign-in too.
- A fallback that is still signed out asks again, on a new card, the next time a turn of the bot tries it or moves past it. So an agent above it that keeps hitting a limit and coming back can bring a new card each time. A turn that fails above it while it [rests](../agent-fallback.md#when-the-bot-moves-on-fallbackreason) as signed out (an hour), with no agent below it to go on, does neither: the failure notice says the fallback is signed out, without a card.
- A thread at work keeps the card that holds its task's message when the user moves it, or its bot, to another agent. The message goes on waiting for that sign-in, though the new agent could answer it.
