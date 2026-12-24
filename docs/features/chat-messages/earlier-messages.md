---
description: Read when you change how a chat on any client asks for earlier messages, or what its list shows at the top.
---
# Earlier messages in a chat

A chat longer than its view asks its computer for earlier messages as the reader nears the top, and says so there: a
spinner row on the phones, **Load earlier messages** on the desktop, a line in the terminal.

A chat shorter than its view never scrolls, so it asks as it opens. What says so takes no room there, so nothing moves
when the computer has none:

| Client | Where |
| --- | --- |
| iPhone | `EarlierRow.swift`: no height when the row is made while the chat follows its newest message |
| Android | `ChatScreen.kt` (`takesRoom`): no height when the row is there from the list's first frame |
| Desktop | `ChatLog.tsx` (`fits`): no height until the rows overflow, or a page failed and the reader has to ask again |
| Terminal | `view/chat.rs`: the line goes in only over a chat taller than its page |

**Known limit**: when the computer does have earlier messages for a chat this short, they go in above, and what was
shown moves down by their height.

Tests: `EarlierRowTests.swift`, `EarlierRowTest.kt`, `e2e/short-chat-opens-still.spec.ts`,
`a_short_chat_stands_still_when_there_is_nothing_older`.
