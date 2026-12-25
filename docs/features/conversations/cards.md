---
description: Read when a choice card a bot puts up in a conversation is missing, stands twice, takes the wrong answer or is lost after a restart.
---
# Choice cards in a conversation

A side of this computer can ask the user something with `request_decision` while it talks on a page or in a group
(`chat/rounds/cards.rs`), as in a [chat](../chat-messages.md#choice-cards). In a group the user made the card stands
there alone, with no copy in the bot's chat.

- **It stands twice.** The card is on the page, and a copy in the chat of the bot whose side asked, which says
  **Conversation · \<who with\>** where a thread's card says **Work · \<title\>**. The alert is the usual one and opens that chat.
- **Answering it.** A press on either answers both. Words typed on the page answer it too; in the bot's chat they are
  for the bot, so the copy has no row for own words (`ownWords: false`).
- **It holds no round.** Nobody has a turn left while the user decides, so the round settles. The question the card was
  set for waits along (`askedFor`), and whoever asked that hears "under way".
- **The choice** joins the open round or opens one (`Cause::Choice`): the side that asked gets a turn on it, for the
  question it was set for. The chat hears of it what that side hands on.
- **It has no time limit.** It ends unanswered when the user stops the page, or when the same side asks the next one for
  the same question. After a host restart it still waits, and a choice whose turn hadn't started gets it then.
- A thread's fork puts its card in its bot's chat the same way.

On the wire the card has `page {id, side}`, `askedFor` and `copy`; the copy `page {id, side, name, card}`.
Events: `decision_asked`, `decision_answered`, `decision_answer_waited` with `chat: group`, and `round_opened` with
`by: choice` ([analytics](../../reference/analytics-events.md)).
