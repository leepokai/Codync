---
description: Read when changing the message box of the iPhone or Android app - its one row at rest and two while it is written in, what holds it open, or what it shows in each.
---

# The message box on the phones

Part of [composer behavior](../composer.md#the-box).

A phone's message box is as low as it can be:

- **At rest one row**, 48 high with corners of 24: the +, the words, the microphone and Call, Send or Stop. Its hint stands in the
  middle. Words that wait in it are one line, cut at its end.
- **Written in, two rows**, corners 22: the words over the buttons, whole and from the left, and among the buttons the model it
  runs on and the dictation engine. Eight lines show at most, then they scroll. It opens as the field takes the keyboard's
  input, not as a keyboard shows, so also with one attached to an iPad, and is one row again once that goes, with words in it
  too. On Android Back leaves the field with the keyboard. A tap anywhere in the box but on a button starts writing.
- **What was opened from it holds it as it is** (`BoxOpening`, `holdsBox`): behind the model panel, the folder picker, a photo or file
  picker and dictation's settings it keeps its rows and a new thread's choices, and afterwards it is written in again if it
  was before.
- **On a fallback** its ↪ stays on the row at rest, with the dot once the login it stands in for is back; a tap opens the model panel.
- **Without eyes**: VoiceOver and TalkBack have an action on the box at rest that says the model and opens its panel.
- **A new thread's box** does the same, with its model in the second row. [Who it is with and where it works](../../design/ui-conventions/new-thread.md)
  stand over it meanwhile, and as long as words wait in it. The box over an artifact always has two rows: it was opened to write in.
- **Call** is wider than the button's other states, so a chat's box, a group's too, keeps
  Call's room whichever shows: the microphone and its engine menu stay where they are
  when a reply ends, and a tap meant for them never starts a call. That menu takes a tap
  up to the end of the capsule it shares with the microphone. The boxes that never call
  (a thread's, a new thread's, an artifact's) keep no such room, and the desktop's four
  are one size.
- While it dictates and nothing is written yet, the dictation bar is the whole box, on every client.
- **It changes in one movement**, the row at its end staying where it is under a finger. With Reduce Motion the new box fades in, in its
  place; on Android without animations it is there at once.

The desktop's and the terminal's keep their rows: they stand beside the conversation's whole height, where a row takes nothing
from what is read.

What the box shows only while it is written in stays in the view meanwhile, unseen and out of reach (`waits`): the sheet or
menu it opened is still there once the keyboard has gone. A sheet takes the keyboard from what is under it on both phones
(on Android `CodyncSheet` does it), or it would be half covered. `ComposerRows.swift` and `ComposerRows.kt` place the two rows.
