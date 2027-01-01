---
description: Read when you change the view an artifact opens in, such as its header, its message button and box, its keys, or the links it may open.
---
# The artifact viewer

The artifact full size in a web view of its own: scripts on, no access to the app, storage of its own. A tapped web or
mail link (on the phones a `tel` one too) opens in the system's app for it, and other schemes go nowhere; the artifact
sending itself or a new window elsewhere without a tap goes nowhere. The desktop app checks the tap in its main process:
a click or Return/Space in the window within a second, after the viewer loaded, opens one link; a touchscreen tap in the
artifact never reaches the main process, so it opens nothing.

The page fills the viewer to its edges, on its own background: [how it keeps clear](page-script.md) of what lies over it.
Loading shows the shared spinner; a failure shows "Couldn't open the artifact" with the error. When the bot publishes the
artifact again, the open viewer reloads it.

## Header

Close (`xmark`, "Close artifact"), the title in the middle (tapping it renames the artifact: "Rename artifact", "Artifact
title"), and a share action: desktop "Save as HTML" and "Open in browser"; iPhone and Android the system share sheet with
`<title>.html`. On the iPhone these sit in the sheet's system bar (`ModalHeader`: the system Close, share as a system
glass button); Android draws them as glass buttons at the same corners. The page runs under the header, which blurs it
there as it scrolls (the chat's soft scroll edge: the iPhone's system bar, Android's `ScrollEdge` in a `GlassStage`, the
desktop's `.scroll-edge`).

A page brings its own colors, so a blur alone would leave the title on them: white on white over a light page in the dark
app. The app's own ground lies between the two, at the page's top as well as scrolled:
[the header over a page](../../design/visual-language/glass-over-a-page.md#the-header).

## Message button and box

A round glass button in the bottom right corner (`text.bubble`, "Message about “<title>”"), so the page has the screen
to itself. It grows into a message box with the keyboard up (`ArtifactMessage` on each client), up to 480 px wide in
the corner on the desktop.

- Its messages are replies to the artifact's card (`entryId`), sent to its bot, in the chat the viewer was opened from,
  also when the card is in another chat of the bot's (its own or a group's, `replies::artifact_card_for`). An artifact
  without a card has neither button nor box: there is nothing to reply to.
- "Collapse" (`chevron.down`) and a message sent fold it into the button again, and so do Android's Back and the
  desktop's `Escape`. A tap on the page doesn't, since that tap is the page's own; one on the box, beside its buttons,
  [stays on the box](../../design/visual-language/glass-over-a-page.md#taps-on-what-floats). On the phones a drag down
  puts the keyboard away, [as everywhere](../../design/ui-conventions/phone-keyboard.md), and leaves the box open.
  Folding waits for the last dictated words, and a message already sent with them goes first; when the words fail to
  come, the box stays open.
  "Collapse" hides while the [dictation bar](../voice-call/dictation-bar.md) is all the box shows.
- It keeps a draft of its own (`<bot>/artifact/<id>`), apart from the chat's, with its files and which of its text was
  pasted, also while it is folded: an artifact left with one opens with the box open, without the keyboard.
- On iPhone the folded button uses the system's circular glass style. Collapse uses a borderless button
  inside the box. The box, and both controls on Android and desktop, use the app's own glass
  ([glass over a page](../../design/visual-language/glass-over-a-page.md)).

## Desktop: focus and keys

The viewer takes focus when it opens, so `Tab` reaches its close key and the message button, `Return` opens the box, and
`Escape` folds an open box, then closes the artifact back to the chat. The title being renamed and an open menu keep
`Escape` for themselves: there it only cancels that. A double tap of the
[voice input shortcut](../voice-call.md#voice-input-shortcut) opens the box and dictates into it. Another artifact, opened
from the Library beside it, takes its place at once, with a message box of its own.

Left open, the artifact is there again when its conversation (a bot's chat, a thread on the Threads page) comes back,
with the panel beside it, at once and without taking the focus, until it is closed or the app quits
(`store/side-panels.ts`); its page loads again. What arrives in the conversation under it stays unread until it closes. A
thread shown as a tab of the details panel or beside a workflow keeps none: its artifact closes when it leaves the view.
The phones' viewer covers the whole screen and the terminal opens the browser, so neither has one to bring back.
