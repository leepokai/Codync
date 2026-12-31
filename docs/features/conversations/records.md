---
description: Read when something a talk came to reaches its chat or thread late, twice or not at all, or before changing the capsule, a round's divider or a conclusion card.
---
# Records: what comes home, and where it shows

A round leaves one record: its topic, what was asked and how it ended, and what its sides handed on. The same record
shows in four places and is never written twice.

| Where | What it says |
| --- | --- |
| The home's chat or thread | The [capsule](../conversations.md#what-the-capsule-says) of that round, once |
| The conversation's page | The divider where the round begins, and a card where something was handed on |
| The next round there | Its forks open with the records of the last five rounds |
| The home's next turn | What came home and hasn't been read |

## Contents

- [What brings something home](#what-brings-something-home)
- [How a home reads it](#how-a-home-reads-it)
- [Where it shows](#where-it-shows)
- [Wire](#wire)
- [In the store](#in-the-store)

## What brings something home

**Another side's words never go straight into a home.** A fork reads them and decides what its home should know.

| What happens | What the home gets | It |
| --- | --- | --- |
| The fork calls `report_conclusion` | A **conclusion**, as soon as it is submitted | Waits for the home's next turn of any kind |
| The same with `now` | The same | Wakes the home |
| The round ends and the fork that opened the talk, or handed out the work, handed on nothing of what came, other than a report it told in a group the user made | The **outcome**, in the other side's own words | Wakes the home |
| No fork could read it: it couldn't start, or its page is gone | The same words | Wakes the home |
| Neither | Nothing | The capsule folds away |

- Each call is one more conclusion, in order. The same words again add nothing, though `now` may bring them sooner. What
  was handed on stays handed on when a later turn fails, the user stops the round or the host restarts, and stands for
  the report its turn read.
- A fork that only told its bot of finished work brings nothing home. The side that was asked, and handed on nothing,
  tells its home nothing either: only whoever opened a talk is owed its outcome.
- A late answer, and what a fork hands on as it reads one, belongs to the round its question was asked in. A report
  belongs to the record of its task.
- **Stop.** What was handed on stays. The questions of that round end as `stopped`, which shows as no failure, and that
  goes to whoever asked as it is: no fork starts on a page the user has just stopped.
- A thread that waits for an answer goes on with it at once, and shows it as that round's capsule.

## How a home reads it

Every turn of a home begins with what it hasn't read, whatever the turn is for, then one list of its open talks and
tasks (`work_status` gives the same list):

```text
<record with="Bo" topic="Token format" where="bot:bo" level="ask">
JWTs for an hour. Ruled out opaque tokens: every service would have to call back.
</record>
```

- `where` is what `search_history` takes to look the talk up. A home finds only pages it is a side
  of, and on a thread's page its briefs and reports too. A home without Codync's memory tools isn't told to look there.
- `as_it_came` marks an outcome: the other side's words, since the fork handed on nothing.
- The level is the stricter of the conversation's and the fork's own turn. Below Allow the topic is left out, and the
  home is told these are that party's words ([below Allow](../conversations.md#below-allow-framed-not-held)).
- **Once.** A turn marks what it has as being read in the write that marks the turn as running. A turn that answered, or
  that the user stopped, has read it. One that failed, or that its agent broke off (a refusal, no tokens left), leaves it
  for the next, and so does a host that dies, unless the turn goes on.
- A chat that is woken takes a turn. A thread at work gets it at its next step. A thread whose task ended keeps it until
  it works again: a conclusion never takes up ended work.
- What waits as the user stops a chat, or comes until its turn has ended, no longer wakes it (`News::stopped`): it goes
  with the next turn ([after a Stop](../chat-messages/stopping.md#what-waited)).

## Where it shows

**The capsule** is made when the round opens and changes where it stands. When something comes home it moves to the end
of the chat: the old entry is marked `removed` and a new one says `brought`. That lights the unread dot and never
pushes. Work handed out has one capsule of its own, in the place of the round that reports it. What its thread asks its
bot shows there too and makes no second one.

**Completed rounds that brought nothing back** fold into a centered line, “1 more round” or “3 more rounds”.
It opens in place and changes to “Collapse 1 round” or “Collapse 3 rounds”. Each capsule is centered as a unit.
Work and rounds still waiting for a reply stay visible.

**The divider** is one entry of the page, kept up to date while the round goes on: topic, state, level. Under it "Carries
the last 2 rounds' records" opens to their topics and states. A capsule opens its page there.
In a group the user made the divider stays hidden until it has a topic (`quiet`).

**The steps** that led to a message on a page or in a group fold into one line over it, "3 steps", where *Show thinking
details* is on. It opens in place. Steps of a turn that ended without an answer are left out.

**The conclusion card** stands where it was handed on: **Conclusion**, "→ Ada", its level, then its words. Long ones fold.

## Wire

| On an entry | Fields |
| --- | --- |
| A capsule: a notice, or in a thread a `user` entry the host wrote | `data.conversation`: `{id, name, bot?, app?, topic?, state?, level, work?, brought?, words?, with?, group?}`, and `data.conversationAnchor`, the divider. `with`: on a page of three or more, everybody but the reader, `{id, bot, name, state?}` with the state of what was asked of them. `group`: the page is a group the user made |
| A message that asks somebody | `data.request.to`: `[{id, state, detail?, name, bot?}]`, one for each it asks |
| A member's message put in a group from its own chat | `data.fromChat: true` |
| A divider: a notice, `style: "round"` | `data.round`: `{n, carries: [{n, topic, state}], topic, state, level, open, work, quiet?}` |
| A conclusion card: a notice of the page | `data.conclusion`: `{home, to, topic, text, level, foldable}` |

`state` is `waiting`, `answered`, `passed`, `failed`, `done` or `stopped`. `id` is null and `words` holds what the home was
handed, or the outcome that came as it was, where there is no page to open. `bot` is whose mark the capsule shows. `removed: true` on an entry hides it.

## In the store

`records` has one row a home and record: `<page>#<n>` or `task:<id>`, with the capsule's entry and the news the
home hasn't read (`store/rounds/records.rs`). Schema 23 makes them from what earlier versions kept
(`store/schema/into_records.rs`).

`record_delivered` counts what homes read, and how it came: `quiet`, `now`, `original` or `failed`. Many `original` mean
forks hand on too little; `failed` should stay near zero. `conclusion_lost`: a home was deleted with conclusions unread.
