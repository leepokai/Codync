---
description: Read when a side of a conversation gets its turn at the wrong time, or a round ends too early, too late or never.
---
# Turns and the end of a round

## Whose turn it is

One side speaks at a time on a page, and each reads what is new there. Only several asked the same thing answer at once,
without seeing each other; of those the user asks, the one named last goes last and reads the rest. A turn the last host
left comes first, then the user's newest words, then everything else in the order it came. Other pages run at the same
time. After ten minutes the next side speaks, and the long turn goes on beside it.

| A turn for | Comes |
| --- | --- |
| What the user wrote | To the sides they name (`@all`: everybody) or answer; else to one: whose card waits there, else who spoke last, else the first. If it passes or fails, the next gets it |
| A question | To its recipient |
| Answers | To the fork that asked, once nobody has a turn left for anything it asked for the same thing |
| Reports | To the fork that handed the work out; what comes back for one question before its turn is one turn |
| A follow-up, the user's choice on a [card](cards.md) | To the fork that set it |
| A turn that looks stuck ([watchdog](../work.md#watchdog)) | To the fork of whoever handed out that work, or asked |
| What its agent left running | To the fork whose agent it was, once that ended |

## When a round is over

Two bots of one computer talk only through their forks. What each fork hands on goes back to the home session it was
forked from:

```text
       Bot A home session                  Bot B home session
               ↓ fork                              ↓ fork
┌──────────────────────────── One round ──────────────────────────┐
│         Fork Chat A         ←─────→         Fork Chat B         │
│        (side session)                      (side session)       │
└─────────────────────────────────────────────────────────────────┘
               ↓                                   ↓
          Conclusion A                        Conclusion B
               ↓                                   ↓
       Bot A home session                  Bot B home session
```

A round settles when nobody has a turn left to take, on its page or for a question asked from it. Then, in one write,
its record is closed, and whoever opened it gets what came of it if its fork handed on nothing
([records](records.md)).
An answer a home is owed and its fork asked on about stays with the page [until that is
answered](../../architecture/permissions/agents-nothing-can-hold.md#when-the-chat-hears-of-it); what else it is owed goes.
Its forks end: the session leaves the agent's history where the agent can do that, and the agent stops.

**Stop** on a page ends the running turn and what waits there. Its questions fail with "stopped" and whoever asked hears
so: that goes to the chat that asked, or to the fork of another page that did. What the stopped turn still says stays on the page, held as its round
was, and it sends and hands on nothing more, adds no task or follow-up, and changes no task, thread or routine
(`settle::check_open`); it may still read them. What was asked from there goes on, but its answer stays where it is
given, and nothing asked later waits for it. Work handed out there goes on too, and what comes back opens a round.

## While a thread works

A thread's work holds no round. When it asks its bot's chat something, that round is over once the bot's fork answered
and nothing else is open there, and what the fork handed on is in the chat's records though the thread's report can be
hours away. The report opens a round of its own: neither it, nor the thread's stop, nor a host restart brings those words
again. A fork that handed on nothing doesn't wake its chat. The thread's next question meets a new fork, which reads what
the last rounds came to. Each of these rounds has its own [capsule](../conversations.md#what-the-capsule-says) in the
chat.

## Why a fork of its own each round

A fork is a snapshot. Suppose Ada and Bo agree to ship on Friday. After they
finish, the user tells Bo in his private chat that the deadline moved to Wednesday. Bo's old fork still knows Friday.
When Ada asks again, a new fork of Bo's chat can use Wednesday. Ada learns about the change through Bo's answer. She
never forks Bo's chat.

```text
             One conversation, in time order
Round 1      Ada's fork  <---- Friday ---->  Bo's fork
Over         Ada's home <- conclusion        conclusion -> Bo's home
Between      nobody speaks here              the user tells Bo "Wednesday"
Round 2      latest home -> Ada's fork       latest home -> Bo's fork
             both read round 1's record and the newest messages
             Ada's fork  <-- Wednesday ---   Bo's fork
```

The page stays, so the user can trace a decision back to the messages that led to it. The two sides may take different
things away from a round. The home, the task itself and unrelated pages go on independently.

Side sessions take no thread seat and [stop when idle](../../plans/idle-and-prompt-cache.md). Keeping the exact home
prefix can make reading it again cheaper. New messages still need processing, and a provider's cache can expire or miss:
a new fork has no guaranteed cache hit or price.
