---
description: Read when you change how a message's text or the message box is laid out on any client, or work on Arabic, Hebrew or other text written from right to left.
---
# Reading direction

A message reads the way its first letter does, with no setting: Arabic, Hebrew and the other scripts written from the
right start at the right edge, the rest at the left. The app around the messages stays as it is; Codync has no
right-to-left language of its own.

- **A reply is laid out block by block**: a paragraph, heading, list item, quote or table each goes by its own first letter, so an
  English paragraph in an Arabic reply still reads from the left. A list's marker and indent and a quote's bar are on
  the side the block starts at.
- **Code always reads from the left**, and inline code at the start of a block doesn't decide the block's direction.
- **The user's own messages and the message box** go line by line on the desktop and Android, and as a whole on the iPhone.

| Client | How |
|---|---|
| Desktop | `dir="auto"` on each block and `dir="ltr"` on inline code (`Markdown.tsx`), `unicode-bidi: plaintext` on `.bubble.user` and `.composer-input` |
| iPhone | `ReadingDirection` sets each block's `layoutDirection` (`BlocksReadBothWays` in `MarkdownText.swift`), only in a reply with text from the right in it: [what a row costs](smooth-scrolling.md#direction-only-where-it-turns). Also a sent message's (`CapsuleWords.swift`) and the message box's (`Composer.swift`) |
| Android | `ReadingDirection` (core) sets each block's `LocalLayoutDirection` (`MarkdownText.kt`); `TextDirection.Content` for sent messages and the message box (`readsItsOwnWay`) |
| Terminal UI | Nothing: the terminal orders right-to-left text itself, or doesn't |

## Where the clients differ

- **Code at the start of the user's own message**: the iPhone skips what stands between backticks, as in a reply. The
  desktop and Android count its letters, so `` `npm test` `` before Arabic makes that line read from the left there.
- **A command's capsule in a line from the right**: its symbol is on the right of the name on the phones, on the left on
  the desktop.
- **A call's record on the phones** sets no direction for what the user or the voice said, only for the bot's replies
  (`CallRows.swift`, `CallRows.kt`).

## Tests

- Which way a text reads: `ReadingDirectionTests.swift` and `ReadingDirectionTest.kt`, with the same cases.
- On screen: `apps/desktop/e2e/right-to-left.spec.ts`, `apps/maestro/right-to-left.yaml` on both phones, and
  `ComposerDirectionTest.kt` (Android, instrumented) for the message box's edges.
