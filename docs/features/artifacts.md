# Artifacts and the Library

An artifact is a self-contained HTML document a bot makes for the user to read as a whole or come back to: a report,
a plan, a comparison, a tracker, a dashboard (Grok Bot's Pages, on the user's own computer). The bot writes the HTML;
the host keeps it; every app shows it as a card in the chat and opens it full size. A chat's **Library** (Grok Bot's)
holds everything made or shared there: its artifacts, the files and images the bot shared, and the ones the user sent.
Asked to change an artifact, the bot publishes it again under the same id, and every open copy shows the new one.

## Bots

The built-in `chat` MCP server has two tools (`host/src/chat/artifacts.rs`):

- `publish_artifact {path, title?, artifact?, notify?}`: the HTML file (absolute or relative to the bot's working
  directory, up to 5 MiB, inline CSS and JS, libraries from a CDN allowed). Without `artifact` it makes a new artifact
  and needs a title; with `artifact` (an id) it replaces that artifact's HTML, and its title when given. The answer
  names the artifact's id. `notify: false` (default `true`) makes an update quiet: no new card in the chat; the
  artifact's newest card (`entryId`) takes the new title and `updatedAt` instead, and the answer has `quiet: true`.
  A new artifact, or one without a card yet, gets its card as usual.
- `list_artifacts {}`: the bot's artifacts, newest first, with each one's id, title, last publish time and the path of
  its current HTML. To make changes the bot edits a copy and publishes that: the stored file is the live one, checked
  against its size and SHA-256 on every read.

When to make one is part of every bot's instructions (`chat::outbox::INSTRUCTIONS`): an artifact instead of a long
message, one artifact per subject, updated rather than made again. A session whose frozen instructions predate
artifacts is told the current Messages paragraph once in the bot's own chat, recorded in `snapshot.told` until a
compaction may have dropped it or its instructions are rendered anew (`context::Missing`).

A publish in the bot's own chat, or in a routine run (whose lane is that chat, in the chat or in a task), also posts
an artifact card there, and one from the bot's chat in a group posts it in that room, signed by the bot (`author`): a final `agent` entry with `{text: "Artifact: <title>", final: true, artifact: {id, title,
updatedAt}}`. Older apps show the text. In a request from another bot the artifact is saved and in the bot's Library,
but no card is posted (`card` in the answer says so), and the bot mentions it in its reply. The same goes for a card
the bot's actor doesn't take within 10 s: the call takes it back, so it is never posted later, and the answer still
names the saved artifact ([sent, not streamed](chat-messages.md#messages-are-sent-not-streamed)). Wherever its card went, the
artifact is the bot's: in the bot's Library, its `entryId` its newest card (in the bot's chat or a group's). A quiet
update refreshes the artifact's existing card from any chat and answers `quiet: true`, with no such hint.

A message about an artifact is a reply to its card: `replyTo` carries the artifact id and quotes it under its current
title (`replies::quote`), and the bot reads a `<codync_note kind="artifact">` (`This is about your artifact "<title>" (id …). Its current HTML
is <path>; …`) instead of the quoted text (`artifacts::note`).

## Host

- Storage: `~/.codync/bots/<bot>/artifacts/<id>.html` holds the newest HTML (replaced whole: written to `.partial`,
  then renamed). The details live in kv as `artifact.<bot>.<id>`:
  `{id, botId, title, size, sha256, createdAt, updatedAt, entryId?, rev}`, where `entryId` is the newest card and
  `rev` the sync rev of the last change. Deleting the bot deletes both.
- API (Control access, like the chat):
  - `library {botId}` → `{items}`, newest first (`host/src/chat/library.rs`): the chat's artifacts
    `{kind: "artifact", at: updatedAt, artifact: Artifact}`, files its bot shared
    `{kind: "file", at, entryId, file: {id, name, size, sha256}}` (read with `readFile`) and files the user attached
    `{kind: "attachment", at, entryId, file: {id, name, size}}` (read with `readUpload`), from its newest 500 messages
    with files.
  - `readArtifact {botId, artifactId, offset}` → `{data: <base64>, size, artifact: Artifact}`, chunks of at most
    384 KiB like `readFile`.
    `botId` is the chat showing it: the bot's, or a group for a member's card there (`artifacts::in_chat`), so the
    apps read a card in a group the way they read one in a bot's chat; `renameArtifact` takes it the same way.
  - `renameArtifact {botId, artifactId, title}` → `{artifact}`. Titles are trimmed, 1–200 bytes, no control
    characters. The newest card (`entryId`) takes the new title too, so older apps and a cache that missed the rename
    show it.
- Event: `{"type": "artifact", "rev", "artifact": Artifact}` on every publish and rename, stamped with a global rev
  like every other change, so the catch-up (`/events?since=`) replays the artifacts changed after the client's cursor.
  Apps upsert what the events bring and fetch the `library` when they show it; one they can't read is skipped
  (no rewind), and older apps ignore it.
- Additive: no `minApp` change. Every app, whose `minHost` (2.58.1) is past 2.25.0, shows the Library without a version check (the desktop once the host's `hello` came); cards need no check, since only those hosts post them.
- Analytics: `artifact_published {change, card, quiet, source}` (and on a failure `outcome: failed` with `error`) and the `library` and `artifact` screens
  ([analytics events](../reference/analytics-events.md)).

## Apps

All four clients show the same things; layout follows each platform.

- **Card** (in the chat, for an `agent` entry with `artifact`): the top of the artifact itself, scaled down and not
  interactive, clipped to the card's corners, over a footer row with the artifact symbol (`chart.bar.doc.horizontal`),
  the title and "Artifact". It shows the newest version of that artifact (from `readArtifact`), whichever card it is.
  Tapping or clicking opens the viewer; the message menu still has Copy, Reply and reactions.
- **Viewer**: the artifact full size in a web view of its own (scripts on, no access to the app, storage of its own; a
  tapped web or mail link opens in the system browser, and other schemes go nowhere; the artifact sending itself or a
  new window elsewhere without a tap goes nowhere, and a card opens nothing. The desktop app checks the tap in its main
  process: a click or Return/Space in the window within a second, after the viewer loaded, opens one link; a
  touchscreen tap in the artifact never reaches the main process, so it opens nothing).
  - Header: close (`xmark`, "Close artifact"), the title in the middle (tapping it renames the artifact: "Rename
    artifact", "Artifact title"), and a share action: desktop "Save as HTML" and "Open in browser"; iPhone and Android
    the system share sheet with `<title>.html`. On the iPhone these sit in the sheet's system bar (`ModalHeader`: the
    system Close, share as a system glass button); Android draws them as glass buttons at the same corners.
    The artifact runs under the header, which blurs it there as it scrolls (the chat's soft scroll edge: the iPhone's
    system bar, Android's `ScrollEdge` in a `GlassStage`, the desktop's `.scroll-edge`).
  - Bottom: a round glass button in the right corner (`text.bubble`, "Message about “<title>”"), so the page has the
    screen to itself. It grows into a message box with the keyboard up (`ArtifactMessage` on each client), whose messages
    are replies to the artifact's card (`entryId`), sent to its bot. "Collapse" (`chevron.down`) and a message sent fold
    it into the button again, and so do Android's Back and the desktop's `Escape`; a tap on the page doesn't, since that
    tap is the page's own. The box keeps a draft of its own (`<bot>/artifact/<id>`), apart from the chat's, with its
    files, also while it is folded: an artifact left with one opens with the box open, without the keyboard. Folding
    waits for the last dictated words. On the desktop the box is up to 480 px wide in the corner, and the voice input
    shortcut's double tap opens it to dictate. The viewer stays open; when the bot publishes the artifact again, it
    reloads. An artifact without a card has neither button nor box: there is nothing to reply to. The message goes to the
    chat the viewer was opened from, quoting the card even when it is in another chat of the bot's (its own chat or a
    group it is in, `replies::artifact_card_for`).
    The button and the box are the app's own glass in the app's theme, denser than the chat's
    ([glass over a page](../design/visual-language.md#color)): the page behind them can be light in a dark app or dark in
    a light one, and the text on them reads over both.
  - The page fills the viewer to its edges, under the header and under the box or its button, on its own background, and
    nothing of it is out of reach: it starts below the header, its end scrolls clear of the box, what it pins to its
    window's top or bottom (`position: fixed`, or `sticky` against the page's own scroll) stays between the two, and a
    page as tall as its window (`height: 100%`, `100vh`) keeps its last row above the box. That follows the box as it
    opens, grows and folds. The strip beside the button, and beside the desktop's box, takes the page's own clicks.
    The card's preview and the saved or shared file are the page unchanged.
    - One script sees to it in every app, run in the page before the page's own code
      (`apps/ios/Kit/Sources/CodyncUI/Resources/ArtifactPage/artifact-page.js`) and posted the box's height as that
      changes. The root is padded at both ends; the script moves what the page pins to its window, or places from it with
      no positioned ancestor (`position: absolute`, such as a full-page `main` at `inset: 0`), and measures `vh` and a
      percentage of the window's height by what shows between the two. A bar sticky inside its own scrolling box, or fixed
      inside a box that holds it (a transform, a filter, containment), stays with that box. What the script writes goes
      back before each recheck, so a later class, media query or the page's own value takes effect. The desktop
      (`artifact-viewer-inset.ts`) and Android (`ArtifactViewerInset.kt`) put it after the page's doctype and any comments
      before it; the iPhone adds it as a user script (`ArtifactPage`).
    - The iPhone tells WebKit of the bar (`obscuredContentInsets`), which starts the page below it, and leaves only the
      bottom to the script: WebKit gives a page no taps where it knows it covered, and beside the button the page shows.
      WebKit takes the bar off an `lvh` but never off a `vh`, so the script measures by `lvh`, the same as `vh` in
      Chromium. And it would end the page's window above the Home indicator, so the viewer's web view says it has no safe
      area: the inset it is given is all there is. The scroll view's insets stay automatic, since that is how a field of
      the page's own gets the room to scroll into view over its keyboard.
    - A style from another origin can't be read, so a `vh` in it still measures the whole window, and a script that reads
      `innerHeight` gets the whole window too (on the iPhone, what is below the bar).
    - Android draws the viewer's web view in a hardware layer, since drawn straight into the blur's backdrop it left parts
      of the page unpainted, and gives it `MATCH_PARENT` layout parameters: with Compose's own, Chromium takes the page's
      window to have no height, and a `height: 100%` page collapses. With the keyboard up its page ends at the keyboard.
  - Desktop: the viewer takes focus when it opens, so `Tab` reaches its close key and the message button, `Return` opens
    the box, and `Escape` folds an open box, then closes the artifact back to the chat. The title being renamed and an open
    menu keep `Escape` for themselves: there it only cancels that. Left open, the artifact is there again when its
    conversation (a bot's chat, a thread on the Threads page) comes back, with the panel beside it, at once and without
    taking the focus, until it is closed or the app quits (`store/side-panels.ts`); its page loads again. What arrives in
    the conversation under it stays unread until it closes. A thread shown as a tab of the details panel or beside a
    workflow keeps none: its artifact closes when it leaves the view. The phones' viewer covers the whole screen and the
    terminal opens the browser, so neither has one to bring back.
  - Loading shows the shared spinner; a failure shows "Couldn't open the artifact" with the error.
- **Library**: the chat's artifacts and the files shared in it, grouped Today / Yesterday / This week (the last
  seven days) / Earlier. An artifact row is the artifact symbol and its title, opens the viewer, and its menu has
  Open, Rename artifact and the share action. A file the bot shared is its file symbol, name and size, and saves like
  its card in the chat. An image the user sent shows a thumbnail and opens full size; other files they sent show their
  name and size. Empty: "Library is empty" / "Artifacts {name} makes and files shared in this chat show here."
  - Desktop: a Library tab in the conversation details panel (Details · Computer · Library · Memory · Settings).
  - iPhone and Android: the same tab in the bot's details sheet, which tapping the chat's title opens.
- **Terminal UI**: a card is a `▤ Artifact: <title>` line. On the selected message, `o` opens the artifact in the
  computer's browser (its HTML written to a temporary file) and `f` saves `<title>.html` to Downloads, like files.
  The Library is a tab of the bot's pages (`L`, ⇧← ⇧→): `↵`/`o` opens an artifact in the browser, `f` saves any row to
  Downloads, `r` renames an artifact.

Desktop: an artifact loads from `codync-artifact://<id>` (`apps/desktop/src/main/artifacts.ts`), its own origin, into
a sandboxed frame: the chat window's content security policy would block an artifact's scripts in a `srcdoc` frame.
What it opens goes to the browser by the Viewer's rule (`https`, `http` and `mailto` only): from the viewer only, after
a click or Return/Space; cards open nothing.

Not yet: public links (Grok Bot's "Anyone with the link"), deleting or pinning an artifact, a group's own Library.
