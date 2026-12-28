---
description: Read when you change what a chat's rows on a phone show or cost as they scroll, such as pictures or selectable text.
---
# Smooth scrolling in a chat

What keeps a phone's chat still and quick while the reader scrolls it.

## Pictures keep their place

A picture's row has its final height before the picture is there, so rows don't jump as pictures arrive. The size comes from
the first of these that has it:

1. **The message**: its `width` and `height`, which the host reads from a PNG, JPEG or WebP (`host/src/chat/pixels.rs`).
2. **The phone**: the file it already holds, or the picture as it was drawn before.

A picture shown lately is kept in memory, so its row has it at once when it scrolls back (`ChatPictures.swift`,
`ChatPictures.kt`).

**Known limit**: some pictures have neither the first time a chat shows them. That once the row still grows, counted as
`chat_picture_moved`; from then on the phone has the file.

- A GIF or a HEIC, and a picture sent before a host that says sizes.
- On the iPhone also a picture in messages it saved before the version that reads sizes: that one kept no size it didn't know.

## Text in a row isn't selectable in place

On the iPhone `.textSelection` roughly doubled what a long row cost as it scrolled into view, so no row has it:

- A message's long-press menu has Select Text, which opens its whole text ([replying to a part](../groups-and-replies.md)).
- A row's words that are no message (a failure, a conclusion, what a thread was told) get Copy and Select Text from
  `.copyActions`.
- The one exception is `CodeBox`: the command of a permission card, and what a tool answered in an opened step.
- Such plain text gives up a whole line when its row is a rounding error too low, which selectable text didn't. So
  `ConversationCell` keeps every row as high as its words.

## Direction only where it turns

On the iPhone a reply's blocks get a direction of their own only when one of them reads from the right
([reading direction](reading-direction.md)). Any other reply is built without it: a wrapper on each block adds to what
every row costs as it scrolls into view.

## Only its own rows are drawn again

On the phones an open chat is drawn again only for its own rows: another bot's reply, or a step under the working line,
changes nothing on the page.

- **iPhone**: views read one bot or chat through `BotStore.bot(_:)`, `chat(_:)`, `messages(_:)` and `transcript(_:)`
  (`ObservedByKey`), never `bots` or `entries` themselves.
- **Android**: pages are handed the part of `AppState` they show, kept as the same object until it differs
  (`PageState.kt`).

## Counting it

A chat that keeps drawing late as it scrolls is counted as `chat_scroll_stuttered`.
