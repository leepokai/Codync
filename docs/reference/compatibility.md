# Client and host compatibility

Clients (iPhone, desktop app on macOS, Linux and Windows, terminal client) and the host update on
different schedules: the iPhone app waits for App Review, the desktop app and standalone hosts
update when their owner (or the automatic updater, on by default for hosts that update themselves) installs a release. Any client can
meet an older or a newer host.

## Workflow retries

Current hosts send an explicit `canRetry` boolean on every workflow step. Older hosts omit it.
In that case the phones keep their previous latest-failed-attempt check, and the desktop canvas
and terminal keep Retry on failed steps. Claude observations remain read-only. An explicit false
always suppresses Retry. The existing retry method is unchanged.

## Rule

Each side names the **oldest version of the other side** it still works with. Versions are
the ordinary release versions (`MARKETING_VERSION`, `host/Cargo.toml`, `apps/desktop/package.json`,
always equal). There is no separate protocol number.

| Floor | Lives in | Meaning |
|---|---|---|
| `minApp` | `host/src/compat.rs` `MIN_APP`, sent in `hello` | The oldest client this host serves correctly. |
| `minHost` | `apps/ios/Kit/.../Models/Compatibility.swift` `VersionMismatch.minHost`, `apps/desktop/src/shared/compat.ts` `MIN_HOST`, `apps/android/core/.../Compatibility.kt` `VersionMismatch.MIN_HOST`, `host/src/compat.rs` `MIN_HOST` (terminal client) | The oldest host this client works with. |

On every (re)connect the client reads `hello` and decides, in this order:

1. its own version is below `minApp` → **Update this app**;
2. the host's `version` is below its `minHost` → **Update Codync on <computer>**;
3. otherwise it syncs normally.

Versions compare as `major.minor.patch` (a leading `v` and any `-pre`/`+build` suffix are
ignored). An unreadable version, or a `hello` without one, never blocks: an unknown is not a
reason to lock someone out.

## What each client does

| | iPhone and desktop (`BotStore.mismatch`); Android (`AppState.mismatch`, `AppStoreConnection.kt`) | Terminal client |
|---|---|---|
| Notice | `UpdateNeededCard` above the computer's bots and in place of the composer; status reads *Needs update* | *Needs update* in the status line, with the reason |
| Update this app | iPhone: App Store page. Desktop: electron-updater check (`apps/desktop/src/main/updates.ts`). Android: text only | Text only |
| Update the host | Desktop on macOS and Windows, its own computer: the bundled host is reinstalled (**Update now**). Any computer whose `hello` has `canUpdate` (the Linux desktop's own too): **Update now** calls `installHostUpdate` ([updates](../guides/updates/standalone-hosts.md)), and the notice reads *Updating Codync on …* until the host comes back newer, or for 10 minutes; then it offers the update again with why. Otherwise: instructions for that computer. The phones also offer it, and any newer release (`hello.latestVersion`), on the Codync row of the computer's card in Computer management; the desktop on SSH computers' cards on the Computers page | `^k` → Check for updates |
| Sync while mismatched | Stopped; `hello` is asked again every 30 s (5 s while an update asked from here runs) and on every reconnect | Continues; sending is blocked |

Update notices name which side needs updating and its minimum version: this app, Codync on the named computer, or a cloud computer updating itself.

Drafts are kept while sending is blocked. A host update restarts the host, so the reconnect
reads the new `hello` and the notice goes away on its own.

**Codync Cloud computers** never ask the user to update the host: every app sends
`Codync-App: <platform>/<version>; minHost=<version>` to the cloud, and a cloud computer below an app's `minHost`
installs exactly that version before the app talks to it ("Your cloud computer is updating…", seconds). The cloud
also holds emergency floors that answer `426 appUpdateRequired` or `426 hostUpdateRequired`
([versions and updates](../features/codync-cloud/updates.md#the-hard-update-for-emergencies)).

A cloud update that hasn't landed after `HOST_UPDATE_WAIT` (10 minutes) stops reading as under way (#802): every app's
card drops its spinner for "Your cloud computer didn't update", pointing to Report an issue, the status goes from
*Updating…* to *Needs update*, and the app reports `cloud_update_stalled` once per wait
([analytics events](analytics-events.md#onboarding-and-conversion)). The card goes when the computer answers on a new
enough host. `watchCloudUpdate` on iOS and Android and `CloudUpdateWait` on the desktop keep the state
(`cloudUpdateStalled`), and each app's `cloudUpdateWaitRuns` says when the 10 minutes run:

- They start over once the link has been connecting again, or the computer offline or asleep, for over 5 s (as while it
  restarts to update). On iOS they also start over when the app goes to the background, and on the desktop when nobody
  looks at the window (hidden, or the computer idle), which lets go of a cloud computer's link.
- Time with the link failed (no network, say) counts, and on Android time in the background. A stall shown or reported
  after that can be an update that landed meanwhile; the next `hello` clears the card.

The iPhone and desktop apps also treat **undecodable data from a newer host** as *Update this app*: an event
that stays undecodable after the one rewind, or a `hello` whose other fields can't be decoded
(its `version` and `minApp` are still read). From an older or equal host it's only logged.

**The cached conversation survives an update.** A client keeps a copy of each computer's bots and newest messages
(its mirror), and an update of the app or the host never empties what a chat shows:

- iPhone and desktop keep their event cursor across app and host updates, so a reconnect catches up only on what
  is new: a catch-up from rev 0 would bring every chat again. Their copy records what it was synced under: a
  mirror format the app raises when it starts to need a field cached rows may lack, and `hello.schema` (the
  host's store schema; a host that sends no `schema` is judged by its version). When either changes, they fetch
  everything again from rev 0 underneath what's shown and, once that catch-up has all arrived (`hello.catchUp`
  events), keep exactly what the computer sent again; a refetch the link cut short starts over. A bot field a
  host update adds shows once that bot next changes.
- Android stores each row as the computer sent it, so a new app or host version keeps the whole conversation: it
  only reads the bots again. Its event cursor stays where it was: a catch-up from rev 0 brings only each chat's
  newest entries, and onto the rows held it could leave a gap paging never fills. The one exception is a change of `hello.schema` (the host's store
  schema), since a migration may rewrite or delete rows in place; a host that sends no `schema` is judged by its
  version. The conversation is dropped then and the chats are empty until the catch-up fills them: refetching
  underneath, as the iPhone does, isn't built on Android
  ([Android parity](../plans/android-app.md#different-from-the-iphone-on-purpose-or-by-platform)).

Apps older than 2.41.0 on a computer in no account lose the relay: `hello.cloud` is null there, which they save, and they have no **Add to account** row. They reach it over Wi-Fi or Tailscale until the computer joins an account some other way, and `hello.joinAccount` stays `false` so they never call `joinAccount`, which takes a certificate now. It raises no floor: a computer in an account is unchanged for them.

Apps older than 2.45.1 would show a voice note (`voiceNote: true`, a sound in `files` and the message in `text`) as its file card only, without the message, so 2.45.1 raises `minApp`.

Apps older than 2.49.0 don't know a bot's box (`work`, `outside`), where its routine runs and other bots' requests now work: the chat's `status` stays idle while one runs, so they show no work and no Stop for it (the chat's Stop leaves the box alone), and a choice card a task raises in the chat still has their **Something else** field, whose text goes to the chat as a message and never answers the card. So 2.49.0 raises `minApp`.

Writing to an item's thread adds only: `itemId` on `send`, `steer` and `unqueue`, `work[].talk` and
`work[].folder`, and the user's own entries in a task's transcript. An app from before it shows the transcript to
read as before, with those entries among the steps, and an item the user reopened elsewhere as working again. A
host from before it sends no `talk`, so a newer app shows no composer there. It raises no floor.

Files in a message to a thread add only: `taskId` on `upload` and `readUpload`, `attachments` on a `send` with
`taskId`, and `work[].talkFiles`. A host from before it sends no `talkFiles`, so a newer app shows no + (and takes no
drop or paste) in a thread's box; an app from before it never attaches there. It raises no floor.

Apps older than 2.39.0 don't read `removed`: a queued message taken back on a newer client (`unqueue`) stays in their
chat as *Not sent — stopped*. Nothing breaks and the message never went out, so it raises no floor.

Fallbacks have no limit from 2.64.3 (they were at most 3). A newer app on an older host still offers a fourth: the host
refuses the save with "a bot has at most 3 fallbacks", which the settings form shows where it was made while the draft is
kept, so nothing is dropped unseen; an older app on a newer host shows and saves every step it gets, only its + stops at
three. It raises no floor.

A choice card's `answerWaits` adds only. An app from before it lists the pressed option that waits as a queued message,
where Remove and Edit make the card ask again; a newer app on an older host, which never sends it, shows only that the
card is answered. *Send now* on the card is `steer` with the card's id, which only a card with `answerWaits` offers. It
raises no floor.

`recallQueued` (2.59.1) is a new method: clients show Edit on a queued message only on a host at 2.59.1 or newer, and
the recalled entry is an `unqueue`'s tombstone (`removed`) with one more field, `recalled`. It raises no floor.

`recallStopped` (2.63.0) is a new method: the desktop and terminal call it on ↑ after a Stop only on a host at 2.63.0
or newer (older: ↑ keeps its old meaning). The entries it takes back are a rewind's. It raises no floor.

`removeLead` (2.66.0) is a new method: clients offer *Remove as lead agent* only on a host at 2.66.0 or newer. An older
client shows a computer without a lead as it did after the lead was deleted. It raises no floor.

A picture's `width` and `height`, in an entry's `attachments` and on a shared file, add only: its size in pixels as shown
(a photo's turn applied), so a chat can keep its place before it loads. A host from before them sends none, and so does a
newer one for anything but a PNG, JPEG or WebP; the chat then learns the size once the picture is there, as before. An older app
ignores them. They raise no floor.

### Outside agents' tools

Agents that aren't Codync bots message with `send_message` (`to`: `bot:<id>` or `thread:<taskId>`, `text`), as bots do. It
was two tools before 2.66.0: `message_bot` (`botId`, `message`, `replyTo`) and `thread_send` (`botId`, `taskId`,
`message`, `mode`). No app calls it, so no floor covers it, and three sides change at different times: the cloud, each
computer, and the tool list an assistant or an open session saved. A call under the other side's name does nothing there
(`unknown tool`), so it is never half sent, and each side takes the other's:

| Who is behind | What happens |
|---|---|
| The computer (before 2.66.0) | It refuses the Cloudflare Worker's `send_message` as an unknown tool, and the Worker asks once more (`cloud/src/routes/assistant-renamed.ts`): to a bot as `message_bot`, refusing what only a thread takes (`accessLimit`, `clientRequestId`), which the old tool would drop without a word; a message to a thread is refused with the reason, since that computer has no side session to answer it; `thread_update` goes as `thread_send` with `mode: "steer"` and the call's own `botId`; one with a title is refused, since that computer can't rename a thread |
| The assistant's saved tool list | The Worker takes `message_bot` as `send_message` and passes `thread_send` on as it is (same file) |
| A coding agent's session open since before the update, or the cloud | The host takes `message_bot` as `send_message`. `thread_send` into a thread the caller started gave its work new words, so it is taken as `thread_update`; into any other it is `send_message` (`host/src/chat/team/assistant/renamed.rs`) |

The host holds an old name to the new rules: `thread_send` into a thread the caller didn't start is answered by its side
session. A `clientRequestId` keeps answering across the update.

The old names are listed nowhere. The host's side goes once `assistant_tool` with `tool: message_bot` or `thread_send`
stops coming from 2.66.0 and newer, the Worker's once no computer before 2.66.0 has cloud assistants on.

## Changing what crosses the wire

The policy is to move people forward rather than carry old formats: a breaking change ships
in **one release** that raises the floor, and updates are held back only as long as someone
couldn't get the matching side yet.

- **Additive changes need no floor change**: new fields (clients decode leniently; new
  Swift fields are optional), new methods, new enum values (kept as strings). A new field may stand in for an old one
  while the old one keeps its meaning for older apps: a bot's `projects` and `worktreeMode` came with the
  host still taking an older app's `cwd` (as the first project) and `threadWorktrees`, and still sending
  `threadWorktrees` and `gitRepo` ([where a thread works](../features/work.md#where-a-thread-works)). Such an older app
  can't change the worktree setting on a newer host: every bot there says `managedWorkspace`, which hides its
  Worktree per thread switch.
- **Renaming, removing or changing the meaning** of anything an older client reads or sends:
  change it, set `MIN_APP` to this release (the phone apps ship with it: `Submit iOS` and
  `Submit Android` ship any release whose `MIN_APP` is above their store's version, even
  without app changes), add a row to the floor history, and re-record
  the wire shape snapshot. That release isn't offered (downloads, updaters, Homebrew) until
  the App Store has the iPhone app and Google Play the Android app (next section), so nobody is asked for an update that
  isn't there yet.
- **Raise `minHost`** when the client's core flows need something older hosts lack. Hosts
  update without review, so this only asks the person to update the computer. An optional
  feature that needs a newer host hides its control instead (a new thread's login
  profiles: without `hello.threadLogins` the desktop lists each agent on its default login only, the bot's on its own; the `/` list's Side question only on a host from 2.55.0, since an older one would run `/side …` as a turn of the bot's with its tools, and its row says why it can't run from the bot's `sideUnavailable` (additive: an older host sends none and the row keeps its usual text); the `/` list later in the text and the skill chips (terminal) only on a host from 2.57.1, since an older one reads only a `/<skill id>` that starts the message, and the agent's own skills there only on a host from 2.57.2, which marks them (`agentCommands[].skill`, additive, so no `minHost` change); Rewind to here only on a host from 2.57.2, which has `rewind` and `rewindPoint` (a client drops such a check once its `minHost` passes it: the desktop, iPhone and Android, at 2.58.1, have none of these three, and on a host below their `minHost` they show the update card and hide every control that calls the host: `hostSupported`); editing memory (the pencils, a note's menu, and the terminal's edit keys) only on a host from 2.58.3, which has `saveMemoryFile`, `renameMemoryFile`, `deleteMemoryFile`, `restoreMemoryFile`, `memoryImportSources` and `importMemory`; the Other computers row's Sandbox switch only for a computer that answers `sandboxSupport` (one without it ignores `sandbox` and always sandboxes where it can); background installs: a stream `hello` without `agentSetups` keeps the install sheet attached, with no *Continue in background*, and closes the terminal on leave, on the desktop, iPhone and Android, [background installs](../features/marketplace.md#background-installs)). A client's `minHost` never rises to
  a release the gate holds ([below](#holding-releases-for-the-stores)): not in the release that
  raises `MIN_APP`, nor in one published while an earlier raise still waits for a store. Each
  store publishes its app the moment its own review passes, so the faster store's phones would
  ask for a host no updater can see until the slower review ends. There, raise `minHost` only to
  a release that is already *latest*, or in the next release once the gate has caught up.
- Floors never exceed the release that ships them (unit tests in both crates check this).
- The encrypted channel's handshake version (`v` in its `hello`, rejected with
  `unsupportedVersion`, close code 4400) is separate: the host must keep accepting every `v`
  a supported client sends. Changing it (2.58.1: `v` 2, the post-quantum X-Wing handshake,
  [remote relay §6.2](remote-relay.md#62-握手)) is a break below `hello`: neither side can read the
  other's `hello`, so the floors can't be compared there. The host's `reject unsupportedVersion`
  carries its `version` and `minApp` instead (from 2.58.1); a client that sees `minApp` above its
  own version shows **Update this app**, and one whose `reject` has no `version` (a host from before
  2.58.1) shows **Update Codync on** the computer, with its `minHost` as the minimum and
  `channel_version_refused` (`needs`) reported. With no channel there is no `canUpdate`, so the
  phones' notice gives instructions instead of **Update now**. The `reject` is unsigned: it only
  picks the notice, and no client ever retries with an older `v`.

### Holding releases for the stores

A release that raises `minApp` would lock out paired phones until their store's review passes, and a
computer set up from it would lock out the phone it pairs with. So what anyone can get
follows the App Store and Google Play:

- **Release gate** (`tools/release-gate.py`, run by `.github/workflows/release-gate.yml` after
  each release, and every 5 minutes while a newer release waits or the Homebrew tap trails the
  latest one, dispatched by the `cloud/` Cloudflare Worker's cron: `cloud/src/release-gate.ts`, token
  `RELEASE_GATE_TOKEN`): releases are published without GitHub's *latest* mark. The gate marks
  the newest fully uploaded release whose `MIN_APP` both stores' versions meet: the App Store's
  iPhone version (`itunes.apple.com/lookup?id=6760984418`, with a query string of its own each time:
  Apple's CDN keeps the bare URL for up to a day after a release) and Google Play's Android version,
  and points the Homebrew tap (cask and formula) at it. Google Play's version is read from the app's
  public listing page (`play.google.com/store/apps/details?id=com.pokai.Codync.android`, the version
  in the page's data before the target and minimum SDK): Play has no lookup like Apple's, and its
  publishing API lists a release from the moment it is sent for review, so only the listing says
  what people can install. While the app has no listing (404) Google Play holds nothing; a listing
  without a readable version fails the run (red, the mark stays) rather than guess. The website's
  download links (`releases/latest/download/…`), `packaging/install.sh`,
  electron-updater and `codync-host update` all read the latest release, so none of them sees
  a release that waits. Every release after a raise waits with it, desktop-only ones too, until
  both reviews pass; within 5 minutes the gate then offers the newest. One store's phones can
  run the new app while the release still waits for the other store, which is why a client's
  `minHost` never rises to a held release (above). The gate itself reads the App Store from
  GitHub's runners (Apple answers Cloudflare Workers with 403). The cron replaced the workflow's hourly GitHub
  schedule, which GitHub ran late or not at all: on 2026-10-20 iPhone 2.20.1 reached the App Store
  at 09:49 UTC while the next scheduled run came at 11:43, so for two hours every phone that
  updated said to update the computer to a host no updater could see. If the Cloudflare Worker can't dispatch
  (its cron logs show `GitHub graphql: 401` or `release gate dispatch: 403`), releases wait for the
  next release's own run or a run by hand. The mark only moves forward on its own (a lookup can
  briefly answer with an older version); to move it back, run the *Release gate* workflow by hand
  with `allow_back` on. `DRY_RUN=1 python3 tools/release-gate.py` prints the decision;
  `python3 tools/release-gate-test.py` checks it. Before the gate, 2.18.0 (the first real raise)
  went straight to the website: in its first day 33 new computers were paired by the App Store's
  iPhone 2.17.0 and received no message from it.
- **Updaters** only compare versions with the latest release; they don't ask the App Store
  themselves (they did from 2.5.0 to 2.19.2, before the gate). The hidden `codync-host compat`
  command stays: the desktop app runs it to read `environment` before installing the host, and
  those older hosts run it on a downloaded update to read its `minApp`.

On the iPhone, the *Update Codync* button of an *Update this app* notice is greyed out with
"still in App Store review" while the App Store has an older version; an unanswered lookup
keeps it enabled (the App Store page shows the truth). Its lookup skips the CDN the same way.

### Reminders

While everything still works, a client behind a newer release gets a reminder, dismissed per
version. A host behind a client gets none: computers update themselves, and the phone usually
trails them (App Store review), so nudging a computer from it would only be noise.

| Client | This app is behind |
|---|---|
| iPhone | Card at the top of the bot list (App Store version from the lookup), *Update* opens the App Store |
| Desktop | *Update to <version>*, then *Restart to update*, on the update card, in the menu bar's Settings → Updates and on the Settings Updates page |
| Terminal client | — (it is the host binary) |

### Wire shape snapshot

`wire_shape_matches_the_snapshot` (`host/tests/e2e/wire_shape.rs`) runs a full turn against a real host
(fake agent: user message, narration, tool call with a diff, plan, permission, final reply),
then records every field path and JSON type of `hello` and the event stream's catch-up (bot
and entry events, entries per kind) in `host/tests/fixtures/wire-shape.json`, together with
the host's `minApp`.

| Change | Test |
|---|---|
| Nothing on the wire | Passes |
| New field | Fails until recorded: `CODYNC_UPDATE_WIRE_SHAPE=1 cargo test --test e2e wire_shape`, no decision needed |
| Field removed, renamed or retyped | Fails, and recording is refused, until `MIN_APP` differs from the recorded one; then record |

So a breaking change can't land by accident: it either keeps the old field or raises the
floor. `null` fields match any type. Not covered: subtrees that depend on the machine rather
than the code (`backends`, `screen`, `urls`, `usage`, including asynchronous usage events), fields the sample turn doesn't produce
(replies, group chats, routines and other method responses), and what the host
accepts in requests. Changes there still follow the rule by review.

## Floor history

Update this table in the release that changes a floor, with the reason.

| Release | Host `minApp` | Client `minHost` | Why |
|---|---|---|---|
| after 2.67.0 | 2.67.0 | unchanged | A group can have [bots of the user's other computers](../features/groups-across-computers.md): its row names them in `remoteMembers`, and on their computers it has `ownedBy`, with whether the computer that has the group answers. 2.67.0 is the first app that reads these. An older one would list such a group as an ordinary one without those bots, go on showing its messages while that computer is away, and save them on the device, though only the group's computer is to keep them. |
| 2.66.0 | 2.66.0 | unchanged | Conversations run in [rounds](../features/conversations.md#rounds), and one set of states says how everything stands: a capsule (a notice's `conversation`) has `state` in place of `status` and gained `work`, `brought`, `topic`, `level` and `app`, a message's `request.to` is a list with a state each, a thread's question to its bot is a capsule too (the `threadAsk` notice is gone), and conclusions are entries of their own. Handed-out work has its capsule on its record. An older app would show no state on a capsule, name nobody on a message to several, and find no capsule for work. Limits on rounds became one brake: a bot's `limits.botRounds` is now `limits.conversationRounds` (for chains across every conversation, other computers' included, on the bot a chain reaches), and `limits.threadMessages` is gone ([conversations](../features/conversations.md#round-limits)); older apps keep only the limits a host sends, so they show neither row. `minHost` can't rise in the same release ([rule](#changing-what-crosses-the-wire)), and a client that read an older host's `status` as nothing would fold away a talk that still waits. So until `minHost` reaches 2.66.0 each client reads that `status` and its `request.to` (one id) in one seam (`old-host.ts`, `OldHostWire.kt`, `OldHostLink.swift`, `tui/net/old_host.rs`), deleted with that floor. On such a host a talk that is over folds, since the answer itself is in the chat, and a thread's question to its bot is a plain line that names the thread and opens nothing. A task's details (`taskWords`) say *unknown method* there; what the task was told is on its thread's page. |
| 2.62.0 | 2.62.0 | unchanged | Memory shows a layer's whole `MEMORY.md` and edits it as one file: `memory` layers no longer carry `entries` (only `used` and `cap`; the text comes from `memoryFile`) and `editMemoryLine` is gone. Older apps read and edit memory line by line through those, so their memory page would fail to load or show nothing and their line edits would fail. |
| 2.61.0 | 2.61.0 | unchanged | Two bots' messages became [a conversation they and the user are in](../features/groups-and-replies.md#two-bots-conversations): the `botConversation` method is gone, bot-message notices no longer carry `botMessage` / `delegationId`, and a conversation is a group an older app would list and count as an ordinary one. Notices written before stay as plain text rows. |
| 2.58.1 | 2.58.1 | 2.58.1 (iPhone, Android, desktop); terminal client unchanged (2.20.1: it talks to its host over loopback, never the channel) | Every key agreement became post-quantum, with no classical path ([remote relay](remote-relay.md)): the channel handshake is `v` 2 (X-Wing), pushes are sealed to an X-Wing push key and mailbox messages to the host's X-Wing box key, which phones now get only from `hello` (the QR is `v=4`, without `bk`). A host from 2.58.1 refuses an older app's `v` 1 `hello`, and a 2.58.1 app refuses a host that can't answer `v` 2, so `minHost` rises to the release that holds `minApp` (the one exception to the rule above: the handshake itself breaks, so no app could reach an older host anyway). Between the two stores' reviews, phones that already updated reach only computers on 2.58.1, which the gate still holds; Codync Cloud computers update themselves (`Codync-App` `minHost`). A [private relay](../../private-relay/README.md) must be updated before or with its computers: an older one refuses the 1216-byte X-Wing `boxKey` in `register` (400), so the computer stays unreachable through it. Pairings, device keys and account approvals stay: `identity.json` moves to `v` 2 with a new box key and the same signing key (written beside it as `identity.next.json` and swapped in after two minutes, so an updater rollback still restarts a host that reads it), and each app makes its X-Wing push key on its own and registers it on the next connection. Older tickets' pushes carry only the generic text. With `minHost` at 2.58.1 the apps' seams for older hosts (the 2.51.0 and 2.57.0 rows: `old-host.ts`, `HostClient+OldHosts.swift`, `OldHostWire.kt`) are gone; the terminal client keeps `tui/net/old_host.rs`, since its floor stays. |
| 2.57.0 | 2.57.0 | 2.26.0 (unchanged) | A bot's `status` (and `outside.status`) names what it shares with a task's `status` and a dot the same way: `needsInput` → `needsYou`, `error` → `failed`. Older apps would read `needsYou` as idle, so a bot waiting on an approval would show neither its amber mark nor a stop. Newer clients still read the old words from older hosts. A Live Activity's `contentState.status` keeps the old words: the relay Cloudflare Worker serves every host version. The bot's `permission` field (Codync's own Approvals) is removed too: the agent's `mode` alone says how a bot is approved, with `ask` / `approveAll` for an agent without modes. Older apps' Approvals row would show the wrong thing. Until `minHost` reaches 2.57.0, each app's old-host seam (`old-host.ts`, `HostClient+OldHosts.swift`, `OldHostWire.kt`) adds the `permission` an older host requires to a thread setup's `approval` (`auto` for `approveAll`, else `ask`), which a newer host ignores; on such a host a bot still set to approve automatically shows by its mode alone. |
| 2.51.0 | 2.51.0 | 2.26.0 (unchanged) | A piece of work is a `task` and what does it a `thread` on the wire: `itemId` → `taskId`, the old `taskId` → `threadId`, `taskEntries`/`taskEntry` → `threadEntries`/`threadEntry`, `maxAgents`/`taskWorktrees` → `maxThreads`/`threadWorktrees`, and a card's `data.task` (an object) → `data.thread` with `data.item` → `data.task`. An older app would send `itemId`, which the host no longer reads: a message to a thread would land in the chat. Until `minHost` reaches 2.51.0 each client has one seam for hosts before 2.51.0 (`old-host.ts`, `HostClient+OldHosts.swift`, `OldHostWire.kt`, `tui/net/old_host.rs`): a call that names a task or a bot's thread settings carries both names (`taskId` and `itemId`, `maxThreads` and `maxAgents`, `threadWorktrees` and `taskWorktrees`) whatever the host's version, so one sent before `hello` or under the last connection's version still reaches the thread on either host; only `threadEntries`/`taskEntries` is chosen by the host's version, and what comes in is read in either shape. |
| 2.49.0 | 2.49.0 | 2.26.0 (unchanged) | Routine runs and other bots' requests work as items in the bot's box, away from its chat: the chat's `status` no longer says they run and its Stop no longer stops them, and a task's choice card in the chat isn't answered by a typed message. Older apps show a running routine as an idle bot with nothing to stop, and their **Something else** answer to a task's card becomes an unrelated message. |
| 2.45.1 | 2.45.1 | 2.26.0 (unchanged) | A bot's voice note is one message: the player and, in `text`, what the bot wrote. Older apps show a message with `files` as the file card only and never its `text`, so they would drop the message. |
| 2.36.0 | 2.36.0 | 2.26.0 (unchanged) | Pairing proves the phone's account with a cloud-signed device certificate; older apps send none, so the host rejects their `pair` with `unsupportedVersion`. |
| 2.34.0 | 2.34.0 | 2.26.0 (iPhone, Android, desktop) | Custom icons are for bots only: `setIcon` rejects `agent:` targets, so older apps' agent icon editor would fail. |
| 2.26.0 | 2.21.0 | 2.26.0 (iPhone, Android, desktop) | What a call's voice hears comes from the host as `call` events (replies, approvals, failures, progress); the apps no longer derive it from the chat, so on an older host a call would never hear the bot. |
| 2.25.0 | 2.21.0 | 2.25.0 (iPhone, Android, desktop) | Voice calls run on the host: the apps start a call, run the voice's tools and end it through `startCall`, `callTool`, `callLines` and `endCall`, which older hosts lack (a Linux desktop or an SSH computer can run one). `logCall` stays for older apps. |
| 2.21.0 | 2.21.0 | 2.20.1 | Memory is files the bot keeps, and the apps only read it: the edit methods (`saveMemory`, `pinMemory`, `archiveMemory`, `forgetMemory`, `clearMemory`, `undoDream`, `answerMemory`, `undoMemory`, `saveMemoryFile`, `deleteMemoryFile`, `restoreMemoryFile`) are gone, so older apps' memory buttons would fail. `memory` keeps its shape, so new apps still read an older host's memory. |
| 2.20.1 | 2.20.1 | 2.20.1 | Reply threads gave way to quote replies: the `thread` method, `send.threadId`, `markRead.threadId`, entry `threadId`, `data.thread` and bot `workingThread` are gone, and old thread replies sit in the main chat. Older apps would open empty threads. The clients no longer leave thread replies out of the chat or read threads, so an older host would show them inline, routine results twice and thread unread counts that never clear. |
| 2.18.0 | 2.18.0 | 2.12.0 | Memory moved from Engram into the host: the memory methods take and return the new two layers, and the Engram ones (`memoryDetail`, `reviewMemory`, `exportMemory`, `importMemory`) are gone. Clients still talk to older hosts; only their memory screen shows an error there. |
| 2.12.0 | 2.3.0 | 2.12.0 | The clients require Engram memory management fields and methods. Older clients can still list and forget memories on the new host. |
| 2.4.0 | 2.3.0 | 2.3.0 | First release with the check. Since 2.3.0 the wire only gained `minApp` and lost the unused `protocol`; 2.3.0 is the oldest pairing verified to work, and a higher floor would lock out hosts that never auto-update. |

Releases that kept the floor on purpose:

- 2.52.0 (`minApp` stays 2.51.0): an agent's own question (ACP elicitation) that has options comes with `ownWords: false`. Apps older than 2.52.0 ignore the field and still show **Something else** on it; words typed there match no option, so they cancel the question and reach the bot as the next message. Kept because the question is new (older apps lose nothing they had), its options still answer it, and the agent hears `cancel` rather than a wrong answer.

- 2.54.0 (`minApp` stays 2.51.0): `agentModels` answers from the list the host kept, and a refresh asks for a new read with `refresh: true`; a list read again behind a kept one goes out only as a `models` event. Older apps send no `refresh` and pass the event over, so their Refresh may show the kept list (for 10 minutes, or until a second press once it's older). Kept because nothing breaks: the list is the one the host last read, and the next open shows the new one.

- 2.55.0 (`minApp` stays 2.51.0 on purpose, decided for this release): a thread the user started alerts as the thread (`threadId` beside `botId`), and a thread without a bot alerts too, its `botId` the hidden box of those threads. Apps older than 2.55.0 ignore `threadId`: tapping a thread's push or desktop notification opens its bot's chat, where the thread's reply isn't shown, and for a thread without a bot the hidden box's own chat, empty and never listed. Push tickets carry no app version, so the host can't hold these back from older apps. Kept because only the tap lands in the wrong place (the alert's text is right, and the thread is in the app's thread list); raising `minApp` to 2.55.0 instead would hold this release until both stores have it ([notification dots](../design/notification-dots.md)).
- 2.61.2 (`minApp` stays 2.61.0 on purpose): a bot's `maxThreads` may be up to `hello.maxThreadsLimit` (99; absent means 6) and is Unlimited (`null`) unless set. An app from before shows a number above 6 as 6 and writes 6 back when the user saves any setting of that bot (every client sends the whole bot); nothing breaks, so the release isn't held. A new app on a host without the flag keeps the number to 6.

## Trying it on a simulator

Run a throwaway Debug host (it registers with the dev cloud) on its own data and port, never
on `~/.codync` or 19222:

1. Build a copy with a patched floor or version into a separate target, then restore the
   source: e.g. `MIN_APP = "9.0.0"` in `host/src/compat.rs` (app too old) or `"version": "2.2.0"`
   in `hello` in `host/src/api/host.rs` (host too old), built with
   `CARGO_TARGET_DIR=<scratch>/hosttarget cargo build`.
2. `CODYNC_HOME=<scratch>/home <scratch>/hosttarget/debug/codync-host serve --port 19333`.
3. Pair the simulator: `POST /api/pairing` with `<scratch>/home/token`, then launch with
   `SIMCTL_CHILD_CODYNC_PAIR_URL=<pairingUrl>`.
4. Swap hosts on the same `CODYNC_HOME` (patched ↔ normal) to see the notice appear in the
   list and in place of an open chat's composer, and go away after the reconnect.

A Debug host is a development build, so its `hello.canUpdate` is false and the notice gives
instructions. To see **Update now** too, also patch `installable()` in `host/src/update/mod.rs`
to return `true` and `request_install` to return `Ok(())` (or an `Err` with a message, for the
failure note); restarting the scratch host unpatched then plays the update finishing.

The simulator has no App Store app, so *Update Codync* ends in a Safari error there; on a
device it opens the App Store.
