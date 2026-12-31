---
description: Read before you change how users attach files, or how a bot shares one.
---

# File attachments

Files go both ways: users attach them, and bots share what they made.

## Contents

- [Files from the user](#files-from-the-user)
- [The camera card](#the-camera-card)
- [Files from a bot](#files-from-a-bot)

## Files from the user

- Composer: the **+** button at the bottom left of the message box. iPhone and Android: a menu with Camera, Photos
  (sent as JPEG) and Files (plus Paste when the clipboard has an image); desktop: an open panel.
- Camera (iPhone and Android, [the camera card](#the-camera-card)): the live camera in a card in the box's place; the
  shutter attaches the photo. Files and images can
  also be dropped on the box or pasted: ⌘V / Ctrl+V on the desktop takes a copied image or file
  (`apps/desktop/src/renderer/views/chat/use-composer-files.ts`, deciding in `composer-files.ts`'s `pasteAction`),
  and text copied with it still goes into the field, marked as pasted. When the paste event holds no files, the
  computer's clipboard is read for them, unless the clipboard has text too (a file's name), which the field takes
  as text; on the phones through Paste in the
  + menu or the field's own Paste (its edit menu, ⌘V on a keyboard), which attaches the clipboard's images and
  pastes its text as text. iPhone: SwiftUI's `TextField` has no image paste before iOS 27, and its `UITextView`
  offers Paste for an image only while it edits rich text, so `ComposerPaste.swift` turns that on while the
  clipboard holds an image and a paste delegate takes the image items out, all of one paste together (text stays
  plain; an item that also carries plain text, like spreadsheet cells, pastes its text); Android: the field's
  `contentReceiver`. A task's thread box takes files the same way ([talking to a thread](work.md#talking-to-a-thread)), where
  its host says so (`work[].talkFiles`).
  Other apps' share sheets send files to a bot too, on iPhone and Android ([share to a bot](share-to-bot.md)).
  HEIC/TIFF/BMP become JPEG (`OutgoingFile.prepared`, CodyncKit). Picked files show as chips above
  the text and can be removed; a message can be files only. Unsent, they stay with the chat's draft, across switching
  chats and reopening the app ([draft lifetime](../guides/composer.md#draft-lifetime)). Group chats take files too: they're
  kept in the group's uploads folder and listed to each member under the message. Up to 100 MB per file.
- Upload: `upload {botId?, taskId?, uploadId, name, offset, data (base64), done}`, 384 KiB per call so each
  stays under the channel's 1 MiB message limit. A repeated chunk is accepted (retry); anything out
  of order is refused. Then `send {…, attachments: [uploadId]}`; the text may be empty. With `taskId` both go to
  the thread of that task of the bot's. A new thread's files go with `startThread {…, attachments}` instead; without
  `botId` they go to the computer's box of threads without a bot ([its files](work.md#other-sources)).
- The Codync relay's budget per link and 10 s (`cloud/src/relay-wire.ts`) fits one 100 MB file at any speed: check a new
  size limit against it. Several files of one message, over about 140 MB within 10 s, still close the link (4008).
- Storage (`host/src/chat/uploads.rs`): `<workspace>/uploads/<uploadId>/<name>` for a personal
  workspace (so reading needs no extra approval), otherwise
  `~/.codync/bots/<bot>/uploads/<uploadId>/<name>`; a thread's files are there under the thread's id, and go
  when the thread bot is deleted. Only UUID ids and plain file names are accepted.
- The agent gets the message text plus an "Attached files" list of absolute paths and reads them with
  its own tools (Claude and Codex read images too). The entry keeps `attachments: [{id, name, size}]`
  for display.
- A queued message taken back (`unqueue`) deletes its uploads: the bot finds nothing of it in its folder, and
  `readUpload` refuses them. One brought back to the box (`recallQueued`) keeps them: the clients send them again by
  their upload ids, and the host deletes those no message went out with a day later. A message Stop dropped keeps its files, for the chat's *Not sent* row.
- Files don't go through the relay mailbox: while the computer is offline, a message with files
  waits in the composer's send button (disabled) instead. A failed send keeps its files on the device
  for Resend until the app quits. After that the iPhone and desktop refuse Resend with an error and the
  message stays failed, never sent as text alone (`filesGone`, `filesToResend`); Android saves the files
  with the pending row and the terminal keeps them in its draft.
- Chat: images show as pictures (tap for full size), other files as cards. Other devices fetch a
  sent file with `readUpload {botId, uploadId, offset}` (384 KiB chunks) and cache it; the sender
  caches its own copy at upload.
- Desktop opens an image in a large panel that fits the window; a large image shrinks to fit
  below the header without cropping, even when the window is resized, and a small one keeps its
  own size. Sent and bot-shared images use the same viewer.
- The desktop viewer zooms (trackpad pinch or ctrl + wheel, two fingers on a touch screen,
  double-click, `+` / `-` / `0`) and moves the picture by dragging or scrolling once zoomed in.
  The header has Copy image (the picture itself on the clipboard, re-encoded as PNG when it is
  another format, decoded straight to at most 36 megapixels so a huge one is never decoded whole) and, for a bot-shared file, the file's Download button next to the close button; while that file downloads or fails, its progress or error shows under the header. A Copy image from a picture's menu that fails shows "Couldn't copy image" in the app's error dialog.
  On every client a Copy image or Copy name started while an earlier Copy image is still fetching or converting takes its place:
  the earlier one leaves the clipboard alone and shows and reports nothing (`CopyRequests`). On desktop a Copy name
  also waits for a picture the clipboard is still writing, so the picture can't land after the name.
  Right-click on a picture, in the chat or the viewer, opens its message's own menu (reactions and Reply) with Copy turned into Copy image and Copy name. iPhone and
  Android open a picture in a sheet that zooms the same way (pinch, drag once zoomed in, double-tap
  to 2.5x and back; at fit size a swipe down still closes it), with Copy image (the picture
  itself; iPhone puts the file's own bytes on the pasteboard, plus a PNG copy when it is not PNG,
  JPEG or GIF, made off the main thread, upright, and scaled down past 4096 pixels on its long side
  like the viewer (`ImageData.largestPixels`), so a small compressed HEIC or TIFF can't run the phone
  out of memory; Android clips the original file as a FileProvider `content://` link) and, for a
  bot-shared file, its Download button by the close button (Android: Share, then Download). Holding a picture, in the chat or the
  viewer, opens that same message menu; in the Library it offers only Copy image and Copy name.
- Terminal UI: has no full-size viewer, zoom or Copy image: a terminal can't draw a picture, and the
  clipboard it reaches is text only. A picture shows as a file line like any other file, and `f` saves a
  bot-shared one, which is how the terminal downloads it. Dragging a file onto the terminal pastes its path, which becomes an attachment (⌫ on
  an empty draft removes the last one), in a chat or while writing to a thread that takes files; sent files show as `▤ name size` lines. It uploads with the
  same `upload` chunks.
- A files-only message previews in the roster as its file names.

## The camera card

+ → Camera puts the live camera in a large rounded card where the message box was (the chat stays above it), grown out
of the + (`Motion.layout`). iPhone: `CameraCard` + `CameraCapture` (AVFoundation) in `CodyncUI/Chat/Camera/`, the
state and photo handoff in CodyncKit's `ComposerCamera.swift`; Android: `CameraCard.kt` (CameraX `Preview` +
`ImageCapture`) and `ComposerCamera.kt`. Both are in the bot's box and a thread's box where it takes files.

- Controls along the bottom, over the picture: Back, or Android's own (no photo), the shutter, and "…" (the system menu
  on iPhone, `DropdownMenu` on Android) with Front camera / Back camera where the device has both, and Flash (Auto, On,
  Off) where the lens has one.
- The shutter takes one photo and closes the card with it among the box's files, named `camera-<seconds>.jpg`: upright
  for how the phone was held (the EXIF turn applied), at most 4096 pixels on its long side, JPEG at 0.85 quality, as a
  Photos pick or a converted HEIC. The front camera's preview is a mirror; its photo is not, so text in it reads the
  right way (the system Camera app's default). A shot that fails says so on the card, which stays open. One shot at a
  time: the shutter waits until the last one is in the box, and Back while it is still being converted drops it.
- Permission: choosing Camera asks the first time (iPhone `NSCameraUsageDescription`, Android `CAMERA` at runtime).
  Refused, the card says camera access is off and its **Camera settings** opens the app's settings; allowed there,
  Android starts the camera on return. A device with no camera says so.
- Video isn't recorded.
- Desktop and terminal: none. The desktop's + opens the file panel in one click, and a webcam photo there would add a
  menu step to the common path and a camera entitlement and usage description to the packaged app; a terminal can't
  show a camera.
- Tests: the Simulator and the CI emulator have no camera, so debug builds take `-cameraStandIn photo|denied|unavailable`
  (iPhone launch argument) or the `cameraStandIn` launch extra (Android) in the camera's place
  (`apps/maestro/composer-camera.yaml`). The live preview, the prompt, lens, flash, rotation and mirroring are checked
  on a real phone.
- Analytics: `composer_camera_opened`, and `composer_camera_closed` with `outcome`, `lens` and a failure's `error`
  ([analytics events](../reference/analytics-events.md)).

## Files from a bot

In its own chat or its chat in a group, a bot calls the built-in chat MCP tool
`send_file {path, name?, text?, reply_to?}`. Paths may be absolute or relative to its working directory.
The optional name is a display filename without folders; `text` makes the file
[a voice note inside its message](#a-voice-note-inside-its-message), and `reply_to` quotes a message above the card
([bots quote too](groups-and-replies.md#bots-quote-too)). Any regular file type is
accepted, including binary, hidden, extensionless and empty files, up to 100 MiB.
Directories and special files are refused. In a group the file posts in the room as the bot's
message, saved with the bot's files like one from its own chat. Routine and delegated turns cannot
publish files. Analytics: `file_shared {source: chat | group | thread, voiceNote, outcome, error?}` from the bot's actor,
the refusal's category in `error` (`not_here`, `no_turn`, `busy`, `cancelled`, `unreadable`, `not_voice`).

The host streams a snapshot into `~/.codync/bots/<bot>/files/<fileId>` and records
its byte size and SHA-256 before publishing a final agent entry with
`files: [{id, name, size, sha256}]`. Copying runs outside the bot actor; Stop,
reconfiguration, timeout and turn completion cancel unpublished copies. A success
response means the file message is already saved; a timeout means it never will be,
since the call takes the share back first ([sent, not streamed](chat-messages.md#messages-are-sent-not-streamed)).
Only a call whose MCP server got no answer at all is unsure, and says to check the
chat before sending again.

Snapshots remain available after the original is edited, removed, or its workspace
changes, and after a host restart. They are in the host's data
directory, not the bot's working directory, and separate from input uploads
(`attachments`, `readUpload`). Older clients show the entry's filename/size text fallback.

The authenticated `readFile {entryId, fileId, offset}` API requires a nonnegative
integer offset within the saved size and a file belonging to that final agent entry
in an undeleted bot's own chat, or in a group it posted there ([across
computers](group-files.md) too). Existing caller permissions apply: paired
clients need Control access. It returns `{data: <base64>, size}` in chunks of at most
384 KiB over loopback, SSH, direct encrypted and relay transports.

Updated clients show a filename, size, file icon and download action. File extension
only selects the icon; it never restricts saving or changes bytes. Desktop uses its
native Save dialog, iPhone hands the verified temporary file to the native share
sheet (including Save to Files; a picture also offers Save Image, which hands Photos the file's own
bytes so a GIF stays animated; the system saves it without a permission prompt, though the share sheet
needs `NSPhotoLibraryAddUsageDescription` in the app), Android saves it to Downloads/Codync through MediaStore
(no storage permission from Android 10, its minimum; a name already there gets a number) and offers
Share (the system share sheet, which holds no save of its own) as a separate action in the card's
menu, the Library row's menu and the picture viewer, and the terminal's selected-message `f` action saves
to Downloads without replacing existing files. Progress and errors appear alongside
the action; cancel stops further reads, discards late responses and removes partial
files. Retry starts from zero. Account/computer retirement cancels its transfers.
Downloads use bounded memory and check size and SHA-256 before save/export.

An image file (by extension) up to 20 MB also shows inline above its card on iPhone,
Android and desktop, tap/click for full size. A sound file (`mp3`, `m4a`, `wav`, `aac`, a
voice note) up to 20 MB gets a play/pause button in place of its icon: the host stamps it
`playsInChat` on the file's metadata (`SharedFile::plays_in_chat`, the one rule; the clients
only read the flag, and a file without it, from an older host, stays a plain card). For either the
client reads the whole file into memory through the same `readFile` chunks, checks size
and SHA-256, and keeps it in the sent-attachment cache under its file id; a failed image
read leaves the placeholder. While a sound loads its button shows a spinner; once loaded
its caption reads elapsed / total time over a progress bar. Tapping or dragging the bar
(clicking on desktop) moves the sound there, playing or paused; its touch area runs past the
4 pt bar without taking layout (on desktop only to the thumb's 12 px height, so a click
anywhere else on the card or player plays or pauses), and VoiceOver/TalkBack adjust or the arrow keys move it five
seconds. Known gap: on iPhone a drag past its end goes back to 0:00 (`AVAudioPlayer`'s answer to a second move there).
A sound that can't be read or decoded, also one that breaks mid-play, goes back to
play and its caption reads "Couldn't play. Tap to retry." (click on desktop), in the app's
language, with no dialog; the next tap reads it again. On the phones, starting a sound pauses the one playing.
Screen readers get one element per card, with play, view and download as its actions; a
double tap runs the first. On desktop the card is one keyboard stop: Enter or Space does its
first action (play, view, else download), and its menu (right-click, Shift-F10 or
VoiceOver's Show menu) lists them all; while the menu is open the card's own keys do
nothing. The terminal UI shows only the card.

On iPhone, a note preserves an active call or dictation session. Once recording ends,
the next play resets the audio session to playback and releases it on pause, stop or
completion; a saved recording category alone does not mean the microphone is active.

On Android a card removed while its sound loads or prepares never plays it: a player that comes later is released
unstarted.

### A voice note inside its message

`send_file {path, text}` sends a message that carries a voice note: one final agent entry
`{text, final: true, files: [meta], voiceNote: true}`. The host accepts `text` only with a
sound the chat plays (the extensions above, up to 20 MiB; `playsInChat`) and
checks it like `send_message` (nonempty, at most 32 KiB). The message counts as one the bot
sent: like `send_message`, the agent's own reply text then stays in the trace. iPhone,
Android and desktop show the player at the top of
the bubble on one centred row (play/pause with its spinner, the progress bar once the length is
known, then elapsed / length, or the size before the first play, the same "Couldn't play"
caption), its glyph on the text's edge, and the Markdown text under it; screen readers
get the player as one element, "Voice note, <caption>", with Play/Pause and Download as its
actions, and the text as its own. The terminal UI shows the file line, then the text. A
voice note sent without `text` keeps its own card. Older clients show the card alone.
Analytics: the host reports `voice_note_sent`, and each app `voice_note_played` (`played`, or
`failed` with the step that broke: `load` or `playback`) when a tap starts a note from its beginning; never the file or the text
([event catalog](../reference/analytics-events.md)).

### Previews

A small PDF or text file a bot shared opens in the app. The host alone decides which: it stamps
`preview` on the file (`chat::files::stamp_previews`), `pdf` for a `.pdf` up to 20 MiB, `text` for
text, Markdown, data and source files (the `TEXT_EXTENSIONS` list) up to 1 MiB. It is stamped on
reading too, so files shared before previews existed have it; the store schema moved to 18 for that,
which makes clients fetch the conversation again. A file without `preview` (another type, too large,
an older host) is a plain card that only downloads. Additive: no `minApp` or `minHost` change.

A tap or click on such a card or Library row opens the preview (it is the card's first action, also
for Enter and screen readers; **Preview** is in its menu); the download button is unchanged. The
viewer is a sheet titled with the file name, with the download (iPhone: share sheet) action. It reads
the file through `readFile`, checks size and SHA-256, shows progress (`{received} of {size}`),
**Couldn't open the file** with Retry when the transfer fails, and **Can't preview this file here**
with Download when the content isn't what its name says (no `%PDF-` header, a locked or damaged PDF,
text that isn't UTF-8). Closing it cancels the transfer and drops the copy.

The content is untrusted. Text, HTML and SVG included, is shown as its source and never rendered or
run. Links in a PDF open nothing. The desktop checks only the `%PDF-` header: a damaged or locked PDF
shows the built-in viewer's own error or password prompt, which the app can't observe, and counts as
opened.

- iPhone: PDFKit's `PDFView`; the file is read into memory and never written to disk.
- Android: `PdfRenderer` in an isolated process (`isolatedProcess`), since the parser reads an
  untrusted file; a temporary file in the cache, deleted on close.
- Desktop: Electron's built-in PDF viewer on the bytes served from `codync-preview://<file id>`
  (`main/previews.ts`), an origin apart from the app's, kept in memory; that frame can't navigate and
  no link opens while it shows.
- Terminal UI: none, a terminal can't draw a PDF; `f` saves the file as before.

Files the user attached are not previewed (images show as before): `readUpload` carries no digest, so
they would need their own integrity rule first.

Analytics: each app sends `file_preview_opened {kind, outcome, error?}` once per opening, never the
file or its name.

This feature adds no previews of other file types, folder packaging, background
transfers, persistent resume or Watch UI. Bots publish no workspace file by themselves:
they call `send_file`.
