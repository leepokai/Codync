---
description: "Read before you change a message box or a list over it, on any client: its row of buttons, keys, drafts, attachments, queued messages, or what gives way on a small phone."
---

# Composer behavior and regression checks

The Electron composer keeps the draft behavior previously fixed in `080b602`
(per-conversation drafts) and `f0abd80` (Shift-Return). Drafts also survive restarting
the client.

## Contents

- [Text and keyboard](#text-and-keyboard)
- [Attachments](#attachments)
- [Queued messages](#queued-messages)
- [On a small phone](#on-a-small-phone)
- [Draft lifetime](#draft-lifetime)
- [Verification](#verification)

## Text and keyboard

- Desktop: Return sends; Shift-Return and Option/Alt-Return insert a newline.
  Confirming a CJK input-method candidate or holding Return does not send.
- The desktop field (`views/chat/ComposerField.tsx`) is a plain-text `contenteditable`
  that CSS sizes from one to eight lines, then it scrolls internally; it steps a line at
  a time, without a growth animation. The draft stays plain text: Shift-Return inserts a
  `\n` into it rather than a block, a paste goes in as plain text, and copying or cutting
  gives the draft's text. A `/<name>` word draws as a capsule where its command acts
  ([commands](../features/marketplace.md#commands)) that copies as its `/<name>`. Drawing a
  capsule replaces the element's children, which the browser's undo can't follow, so the
  field keeps its own undo and redo (`composer-history.ts`: ⌘Z / Ctrl+Z, ⇧⌘Z,
  Ctrl+Shift+Z / Ctrl+Y and the Edit menu; letters typed in a row are one step). Its
  right-click menu, with the spelling suggestions, is the one of
  [every desktop text field](../design/ui-conventions.md#text-fields-right-click-menu-desktop).
- The call, send, stop and interrupt actions share one button. Its symbol and
  colors transition without replacing the button or losing keyboard focus.
  On the phones Call is wider than the others, so a chat's box, a group's too, keeps
  Call's room whichever shows: the microphone and its engine menu stay where they are
  when a reply ends, and a tap meant for them never starts a call. That menu takes a tap
  up to the end of the capsule it shares with the microphone. The boxes that never call
  (a thread's, a new thread's, an artifact's) keep no such room, and the desktop's four
  are one size.
- **A press meant for Stop never starts a call.** The button turns into Call under the finger when a reply ends, so
  Call takes a press only once it has been there for 500 ms, and only one that began on it: a press that began on Stop
  does nothing when it is let go, however long it was held, also when it slid off the button and back. The same after Send and Interrupt, so the second tap of a
  double tap on Send doesn't call either. An ignored press starts the 500 ms again, for taps in a row. A box that opens
  with Call calls at once, and Send, Stop and Interrupt never wait. One guard per client: `call-guard.ts` on the
  desktop, `CallGuard.swift`, `CallGuard.kt`. 500 ms is about what it takes to see the change (some 250 ms) and to hold
  back a finger already moving (some 200 ms), longer than the gap in a double tap (Android's limit is 300 ms), and what
  [Chromium](https://chromium.googlesource.com/chromium/src/+/main/ui/views/input_event_activation_protector.cc) (the
  double-click time, 500 ms) and Firefox (`security.notification_enable_delay`) give a prompt that opens under the
  pointer. The button is not greyed out or disabled meanwhile: a keyboard keeps its focus there and
  VoiceOver or TalkBack reads "Call", not "dimmed". Their activation has no press to look at, so it counts from when it
  acts. On the desktop a held Enter acts once. `call_press_ignored` counts what was held back
  ([events](../reference/analytics-events.md)). The terminal UI has no calls.
- Over an open artifact it is the same composer with a draft of its own, and it folds
  into a button: Collapse, a sent message, Escape on the desktop and Back on Android fold it
  ([the artifact viewer](../features/artifacts/viewer.md#message-button-and-box)).
- Attachment rows, mention suggestions and the conversation inspector animate
  both opening and closing. Rapid toggles cancel pending reveal callbacks.
  Reduced Motion removes these transitions.
- iOS keeps its native multiline field, keyboard and existing Motion animations.
  Programmatic draft replacements clear the previous `TextSelection` before changing
  the string; iOS 18 can otherwise trap while converting stale indices to UTF-16.
  The field can still hand back a selection of an older, longer draft, in UTF-16
  indices that pass a plain `<= endIndex` check and trap on CJK or emoji text (the
  `/` list crash), so `ComposerText` reads the caret only after mapping it onto the
  current text (`String.position(of:)`; `String.Index(_:within:)` traps here too).
  Android's `TextFieldState` keeps Int offsets bounded by the text, so it has no such case.
  Keyboard edits bind directly to the local text and selection to preserve IME input.
  With a hardware keyboard (iPhone/iPad), Return inserts a newline at the cursor
  and ⌘↩ sends (send state only); on Android, Enter inserts a newline and
  Ctrl/Meta+Enter sends (send state only).
  The terminal uses immediate text layout, with Shift/Alt-Enter (where supported)
  or Ctrl+J for a newline; it has no voice button or graphical inspector animation.
- After a send the iPhone's box keeps the keyboard, while a chat's box on Android usually closes it (10 of 12 sends of
  one flow in the cloud, 2026-12-31): its field is off while the phone saves the message (`enabled = !queuing` in
  `MessageComposer.kt`), and Compose takes the keyboard and the focus from a field that goes off. A save that is over
  before the box is drawn again never turns it off, and the keyboard stays. A thread's box there (`ThreadComposer`)
  never turns its field off, so it keeps the keyboard. A tap on a chat's box brings it back: a Maestro flow that needs
  it up on Android taps first and checks for one of its keys (`project-provider.yaml`).

## Attachments

iPhone and the desktop app show local image attachments as thumbnails above the text field,
with a remove button in the upper-right corner. The entire image fits inside the
preview; its original data remains the attachment sent to the host. On iPhone,
ImageIO creates display-sized thumbnails off the main actor; the desktop app
(`views/chat/ComposerAttachment.tsx`) lets the browser decode the image. Invalid image data falls
back to the filename chip, as do non-image files. Multiple attachments scroll
horizontally and remain removable individually.

On the desktop ⌘V / Ctrl+V in the field attaches a copied image or file; text
copied with it still goes into the field as plain text, marked as pasted, as
on the phones (`pasteAction` in `views/chat/composer-files.ts`).

On the iPhone a copied image goes in through the field's own Paste (its edit
menu, ⌘V) or **Paste** in the + menu. To offer Paste, the composer only checks
whether the clipboard holds an image (`hasImages`, and `changeCount` while the
field edits: no content read, no paste notice); it never suggests the clipboard
on its own and attaches nothing until the user pastes. Picking a photo or image file, or taking one with + → Camera
([the camera card](../features/file-attachments/camera-card.md)), uses the same preview.
A draft containing only attachments shows Send, including when another reply is
running (the message is queued).

The terminal UI keeps its filename row and backspace removal: its text renderer does
not implement terminal image protocols. Sending and limits: [file attachments](../features/file-attachments.md).

While replying to a message, the composer shows its quote on top: `text.bubble`, “text”
on one line and an X that cancels (the terminal UI: `↳ “…”`, esc cancels). The
placeholder reads "Reply…", and leaving the chat cancels the reply. See
[replies](../features/groups-and-replies.md).

## Queued messages

While the bot works anywhere (its own chat, a room, a routine), the user's queued messages leave the transcript and
wait above the box, oldest first, one line each: the desktop's tray tucked under the composer's top edge
(`views/chat/QueuedMessages.tsx`), the phones' card over the box (`Chat/QueuedMessages.swift`,
`QueuedMessages.kt`), the terminal's band over its input (`view/queue.rs`). An idle bot takes the next message at once,
so the chat keeps showing that one. An option pressed on a choice card that waits for the turn is in none of these lists
(`isShown` on the desktop, iPhone and Android, `Entry::hidden` in the terminal): its card says that it waits and has its
*Send now* ([choice cards](../features/chat-messages.md#choice-cards)).

A long queue stays bounded, so the chat keeps its room. The desktop's tray stops at about four and a half rows and the
phones' scrolling area at 190 pt/dp, or sooner [on a small phone](#on-a-small-phone). When the rows overflow, a caption
above them shows the total and a down arrow while more rows are below. At the end only the total remains. The oldest row
(next to go) stays in view except that a message sent from that device scrolls to its new row. The terminal shows at most
three rows and counts the rest.

Each row has icon-only Edit (`pencil`), Send now (`arrow.turn.down.right`) and Remove (`trash`); the terminal has `S`
(send the oldest now, or with none the answer a choice card waits with), `D` (take back the newest) and `Y` (edit the newest; `E` on a thread's page). On the terminal a host older than
2.39.0 has none of them, so the rows only show (the desktop, iPhone and Android, whose `minHost` is 2.58.1, only wait for the host's
`hello`); one older than 2.59.1 has no Edit, on every client. Remove hides the message at once and
brings it back if the host refuses. While Send now waits on the agent (the entry's `steering`), the desktop, iPhone
and Android grey all three on that row. What each does on the host: [turns](../features/context-and-memory.md#turns).

**Edit** (`recallQueued`) brings the message back to this device's box to change and send again. The row's buttons
wait (greyed) until the host answers, and nothing is filled in before then, so a message the agent took meanwhile never
shows twice: the host answers `{text, attachments, replyTo?, pasted?}`, or `{refused: "sent" | "sending" | "gone"}`
(the agent has it, Send now still waits on the agent, or it is gone), which shows as an error with the box left as it
was. The words go before a draft already in the box, a blank line between, as a [rewind](../features/rewind.md)'s do;
the files join the box's as files already on the computer (`uploaded` on iOS and desktop, `upload` on Android, the
terminal's `uploaded`), sent again by their upload ids without uploading; a quote comes back to the chat's box; pasted
text stays marked pasted. The box's outline flashes once (`Motion.flash`, 0.7 s). Sent again, it queues at the end.
↑ in an empty box brings back the newest queued message on the desktop and in the terminal (again, while the box
holds what that ↑ left: the one before; once typed in, ↑ moves the caret). Android checks the box can
hold the message (size, file count) before asking, and the terminal keeps a thread's recalled message for its page if
it closed before the answer. The draft is this device's alone; other devices see the row leave.

Right after a Stop, ↑ in the empty box of a bot's own chat with no queued message brings back the message the Stop
interrupted (`recallStopped`, desktop and terminal): a [rewind](../features/rewind.md#up-after-a-stop) that answers
like `recallQueued` and fills the box the same way.

## On a small phone

The phones' box grows with what is typed up to eight lines, then the words scroll in it. On Android it also stops at the
lower end of the page's header, in a chat, in a thread and over an artifact: a small phone's keyboard leaves room for
fewer lines. A new thread's box doesn't (`NewThread.kt`): eight lines can cover most of that page's Back button. Where
room is short, this gives way, in this order (`BoxRoom.kt`):

1. the words, down to the line being typed;
2. the queued messages over the box, down to one row, and that one too where a list needs its room (in one frame, so the
   chat shows there until the list has grown);
3. the `/` or the `@` list, down to two rows, or to three in a `/` list with headings, which count as rows;
4. only then the header, which the box goes on over. A screen too small for that too shows less of the list.

The box doesn't stop at the find bar or a call's bar, just under a chat's header: a long message or a list covers them
(read in the code, not tried on a phone).

The line being typed and the whole row of buttons always show, but on a screen shorter than the box
([counted](../reference/analytics-events.md) as `message_box_cut`). On a phone of 360 by 640 dp a keyboard of 312 dp
leaves 226 dp under the header: a box of one line takes 106 dp of them and leaves a list 114, two bots, or one command and a
half with what they do under their names, so that list goes on over the header. A new list over the box puts its rows in
`RowsToScroll`, which says how many it can do with; any other part keeps its whole height. Before it is laid out, every
part is asked how high it must be, and one in a row how wide it would be with no end to its height: a `Layout` of our own
in the box must give a size then too (`ChipLabel`).

On the iPhone the header is never reached: the box, the queued messages and the lists get what lies under it together,
share it evenly and scroll in their parts (`BoxUnderLists.swift`). The box's part is never less than the line being
typed and the row of buttons, which at the largest text size take more than half of it on an iPhone SE. When a list
opens and makes the box shorter, its words scroll on to the line being typed (`keepsCaretInView`).

## Draft lifetime

Text is saved exactly, including leading/trailing whitespace, blank lines and emoji.
Each chat has its own draft. Switching chats or reopening the client restores its
text and its attached files. Deleting a bot removes its drafts, files included. A new
thread's box on the phones has one per computer, which can still hold words just sent
([known limits](../features/work/in-the-apps.md#a-threads-page)).

Desktop stores text in a versioned localStorage record per account context and
computer, independently of transcript caches. iOS uses its account-scoped
SharedStore defaults with a separate map per computer. Start over and Delete account on iOS erase
these values with the rest of the account data; signing out keeps them. Retired desktop/iOS stores cannot
write late edits over a newly opened store.

The iPhone's box (`Chat/Composer.swift`) owns its text, the store keeps a copy, and each follows the other. When the
text changes, one watcher takes out a command that Backspace cut into and saves the box as it then is, in the same
step; another puts a draft saved from elsewhere (a rewind's message, a recalled queued message) into the box. Never
save the text the change came with: that is the command less its last letter (`/pd`), which the second watcher puts
back into the box while the emptied box is saved in turn, and so on until SwiftUI stops them. Android has no such
loop: `CommandEdits` (`MessageComposer.kt`) doesn't save the edit that took a command out, only the text it leaves.

The terminal saves text under `CODYNC_HOME` (normally `~/.codync`), in a private,
atomically replaced `tui-drafts-<URL hash>.json` file for each host endpoint.
Its existing send flow keeps a draft until delivery succeeds and preserves newer
text if an earlier send finishes later. Save failures leave text in the session
and display an error. Desktop/iOS submission transfers the text to their existing
message/outbox flow and clears only that destination's draft.

Drafts are local to each client, not synchronized between devices.

A draft's files are kept beside its text, by the same draft key, and go when it is sent,
when they are removed from the box, or with the draft:

- iOS: copies in the caches (`SharedStore.Context.draftFilesFolder`, per account context and computer, named by
  file id), referenced from the `composerDraftFiles` map (`BotStore+DraftFiles.swift`); reopened ones are
  memory-mapped, not read. Start over, Delete account and forgetting the computer erase them; signing in moves them with the drafts.
- Desktop: the files' bytes in the window's IndexedDB (`codync-draft-files`, one record per account context,
  computer and draft; `store/draft-files.ts`). They come back a moment after the window opens; files added
  before that go after them.
- Android: copies in the account's outgoing folder, named in the draft book (`DraftBook`, `AppStoreDrafts.kt`).
- Terminal UI: the dropped paths themselves (the files stay where they are), in `tui-draft-files-<URL hash>.json`
  next to the text.

A kept file that is gone at the next start (iOS emptied its caches, the terminal's file was moved) or can't be read
is left out of its draft, and `draft_files_restore_failed` counts it ([analytics events](../reference/analytics-events.md)).

## Verification

Run desktop type checking and unit tests, the iOS package tests, and host CI checks
as described in [development](development.md#component-checks). Regression tests
cover exact-text restoration, independent destinations, selective clearing,
retired stores, and send acknowledgements arriving after new text is entered.

The desktop's `e2e/command-capsules.spec.ts` walks the `/` list mid-text, picking, stepping over
and removing a capsule, undo, Shift-Return, sending and `/plan`'s capsule in the box and the bubble.
On the iPhone, `ComposerCapsuleTests.swift` puts the real box in a window and presses Backspace twice after `/new `:
the first takes the space, the second the whole command, out of the box and its saved draft. On both phones the
`command-chip` Maestro flow picks a skill, erases it, picks it again and sends it with words after it.

`BoxRoomTest.kt` (Android, JVM) checks the order in which a small phone's parts give way, and `SmallPhoneBoxTest.kt`
(instrumented) the real boxes: a long message in a chat, in a thread and over an artifact; in a chat a long `/` list, on a
screen too small for it too, an `@` in a long message, queued messages and an `@` under them; in a thread a `/` list over
its model chip. On the iPhone `SmallPhoneBoxTests.swift` opens an `@` list over eight lines, and puts queued messages over
the box at the largest text size.

`ComposerRowTests.swift` on the iPhone and `ComposerRowTest.kt` on Android (instrumented) lay out the real box and change
its button from Stop to Call, Send and back: the microphone and its engine menu must not move, and an artifact's box must
keep no room for Call. Android's also taps the capsule's end, over a layer that takes taps as the chat behind the box
does, and the menu must open.

The guard's own tests move its clock (`call-guard.test.ts`, `CallGuardTests.swift`, `CallGuardTest.kt`). On the real box,
`StopBecomesCallTest.kt` (Android, instrumented) and the desktop's `e2e/stop-becomes-call.spec.ts` hold the button down
while the reply ends and let go on Call. On the iPhone the `stop-becomes-call` Maestro flow does, with a script on the
computer that ends the reply while the finger is down.

For a host-free visual check using the actual Electron renderer components:

```sh
cd apps/desktop
node tools/composer-check/serve.mjs
# Open http://127.0.0.1:5198/tools/composer-check/
```

The fixture never connects to the host or sends to a real bot. Check typing,
chips, undo, Shift-Return, CJK composition, eight-line overflow, width changes, bot switching,
replies (Toggle reply), reload restoration, offline sending, call/send/stop/interrupt changes,
attachment removal, inspector opening/closing and Reduced Motion. The fixture's
sent-message log and drafts are separate from real account data.
