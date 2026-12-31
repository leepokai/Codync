---
description: Read before you add or read a field of a message that says who sent it, at which level it came or whether its turn was held (level, rowLevel, held, fromThread, mcp, ceiling).
---
# Message fields

What a message keeps in its `data` about whose words it is and what holds the turn that handles it. Part of
[message levels](../permissions.md#message-levels). The level is on the message, not in memory, so a restart, a fallback
agent and a resend work it out again. What the clients show of it:
[whose words a thread got](../../features/work.md#whose-words-a-thread-got).

| Field | Shape | Means |
|---|---|---|
| `level` | `ask`, `auto`, `allow` | The level it came with (`level::stamp`). An outside party's message without one, or with a word this host doesn't know, counts as `ask`; this computer's own as `allow` (`level::of`) |
| `rowLevel` | `ask`, `auto` | This computer's own [access row](../../features/codync-network.md#access-rules) holds the turn that handles it. That turn doesn't carry it on |
| `carried` | `true` | Its sender's turn was already held for another party, so the recipient carries the level on too, even inside one app |
| `here` | `true` | An answer from another of this computer's bots or threads, whose own row holds the turn that reads it |
| `mcp` | `{label, client, from, limit?}` | An outside app wrote it itself. `limit`: what the app held this call to (`StartedBy::mark`) |
| `relay` | `true` | From the bot's chat: what it passed on to its thread |
| `fromThread` | `{taskId, title, botId, app?: {label, client, from}, titleHidden?, ended?}` | Another thread sent it. `app`: an outside app started that thread. `titleHidden`: `title` is a stand-in, since the thread that reads it may not see the real one. `ended`: the host's own word that the thread ended, not that thread's |
| `held` | `ask`, `auto` | The turn that handled it really ran in a more careful mode because of it (`mark_held`). Missing when nothing was lowered |
| `ceiling`, on a permission card | `ask`, `auto` | The card is of a held turn, so it offers no "Always allow" (`hold_permission_card`) |

- **Clients show `held`, never `level` or `rowLevel` by themselves**: a level that lowered nothing says nothing to the
  user.
- **A thread's title** is shown to every thread of this computer. An app's thread sees its own app's titles, and this
  computer's when the app has the `allThreads` scope, never another app's (`names::sees_title`).
- **An added field stays optional**: an older client ignores it, and a client on an older host finds it missing.
- Analytics: `cross_domain_message` when a message goes between two trust domains (`from`, `to`, `via`, `level`,
  `outcome`), never what it says.
