---
description: Read before you change the Android app's parity with the iPhone's, or check the app on a real phone.
status: building
updated: 2027-01-01
---

# Android parity and acceptance

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Not done yet](#not-done-yet)
- [Different from the iPhone on purpose or by platform](#different-from-the-iphone-on-purpose-or-by-platform)
- [Shared deployment](#shared-deployment)

## Goal

Android users get the iPhone's app, screen for screen. Done when every iPhone screen and flow is on Android, or stands under [Different from the iPhone](#different-from-the-iphone-on-purpose-or-by-platform) with its reason, and what an emulator can't show was checked on a real phone.

## Decided

- 2026-10-18: The app is a 1:1 port: each screen is built from its iOS source (`apps/ios/Views`, `apps/ios/Kit/Sources/CodyncUI`) with the Android `design` module ([Android README](../../apps/android/README.md)). Why: not recorded.
- 2026-10-18: Product logic stays in the host. Why: every client needs it ([host owns the logic](../architecture/overview.md#host-owns-the-logic)).
- 2026-10-18: On-device voice never falls back to online recognition. Why: not recorded; the iPhone doesn't either.
- 2026-10-18: *Jump to latest* is an opaque disc. Why: it sits in the scrolling content, so there is no blur under it.
- 2026-10-24: The Play listing reuses the App Store's copy and screenshot captions. Why: not recorded.
- 2026-10-24: Talk to Codync in the app icon's shortcuts stands in for the iPhone's Shortcuts actions. Why: those are Apple App Intents.
- 2026-10-26: Pull to refresh uses the chat's indicator, where the iPhone uses the system's. Why: not recorded.
- 2026-11-01: The checks that need a key, a microphone or a real phone are put off, not dropped. Why: there was no valid OpenAI key, and a phone couldn't be spoken to from the Mac.
- 2026-11-12: When the host's store schema changes, Android empties its chats and fills them again, where the iPhone refetches underneath what it shows. Why: doing the same means marking the rows sent again across restarts, left out while a schema change stays rare.
- 2026-11-19: The release gate waits for the version on Google Play too ([holding releases](../reference/compatibility.md#holding-releases-for-the-stores)). Why: the app has a listing since then.
- 2026-12-04: Download saves a shared file to Downloads/Codync, and Share is an action of its own. Why: Android's share sheet has no save.

## Parts

| Part | State | Pull request |
|---|---|---|
| The app: chat, composer, settings, voice, remote screen, notifications and widgets ([coverage](android-app/coverage.md)) | built | #151, #152, #154, #155 |
| Several computers, memory, dictation, and the iPhone's settings, widgets, calls and update notices | built | `af71e70622`, `07cbaaf103` |
| [Google Play](android-app/play-release.md): listing, submission from CI, production since 2.49.1 | built | `dc466cbf2f` |
| [Checks on a real phone](#not-verified-needs-an-account-a-key-a-device-or-the-real-mac), and the [open boxes of the release](android-app/play-release.md) | open | |
| The default push relay URL in `apps/shared/Config/{dev,main}.plist`, so that the Android build stops parsing the iPhone's `SharedStore.swift` | open | |

## Open decisions

- How Play's reviewer reaches a computer: a demo video of pairing and a chat, or a reusable demo host. No recommendation yet; no record says what App access holds today.

## Not doing

- Live refresh of the Bots tile, blur under *Jump to latest* and the outcome in a notification's visible text: [Android's own limits](#different-from-the-iphone-on-purpose-or-by-platform).

## Not done yet

Where the Android app still fell short on 2026-11-01. Everything else in [the coverage table](android-app/coverage.md)
was walked through on an emulator against a real host (several computers: two disposable hosts
on one emulator, 2026-10-31). The account flows were walked on 2026-11-01 against the dev cloud, with the emulator
signed into a worktree sandbox's test account (`npm run phone-account`, [Dev app isolation](../guides/dev-app/worktree-sandboxes.md)):
the sandbox computer in the account, Ask for access approved on the computer, *Revoke this phone's access* (the cloud
grant is revoked, the card goes back to *Ask for access*), and an older copy of the computer shown as such. Push delivery was walked on 2026-11-01: a debug build with Firebase
(`-PcodyncGoogleServicesFile=<google-services.json>`) on the Google APIs emulator, killed, got a bot's
*Task complete* alert through the dev relay and FCM (pushes wait while any phone, an iOS simulator
included, is connected to that computer).

### Not verified (needs an account, a key, a device or the real Mac)

Every row is ported. On 2026-11-01 the maintainer put off the remaining checks: OpenAI until a valid key is saved,
Speech mode until a phone can speak into its microphone (no sound from the Mac), the physical-device rows until
device acceptance, and the account flows on main (they were walked on dev; main has had the same
`0004_android_devices` migration since the 2.34.0 merge, but no Android phone has signed in against it yet).

| What | Code | What it needs |
| --- | --- | --- |
| Push on a phone running the Play build, and the background Live update refresh | `PushService.kt`, `AppStoreNotifications.kt` | A phone with the official build; alert delivery through FCM is verified on the emulator |
| OpenAI Realtime and Speech mode with a real key | `WebRtcPeer.kt`, `core/.../OpenAIRealtimeEngine.kt`, `CloudSpeechEngine.kt` | A valid OpenAI key on the paired computer. Gemini Live was walked on 2026-11-01: the session reached Gemini's `setupComplete` and listened, on the key saved on Codync Dev. The OpenAI key saved on the production host was rejected (*Incorrect API key*), and the call fell back to on-device voice with its notice |
| Remote screen: Chinese IME composition, a hardware keyboard, the TURN relay path and its credential renewal | `ScreenKeys.kt`, `ScreenSession.kt`, `ScreenView.kt` | A computer it's safe to type into, and a signed-in host for the relay; viewing, trackpad and pinch zoom are verified |
| On-device voice with a live microphone | `PlatformSpeech.kt`, `LocalVoiceAudio.kt` | A phone; on the emulator the recognizer was fed the speech fixture |
| Camera QR pairing (focus and 1080p frames), launcher widget refresh, foldables, TalkBack end to end | `QrViewfinder.kt`, `CodyncWidgets.kt` | Physical devices; portrait lock with the rotating screen viewer, 130% text and TalkBack's Move up/down were checked on the emulator |
| Google Play's review window, and update info from Google Play itself | `AppUpdates.kt`, `ReviewPrompt.kt` | An install from Google Play (a debug build gets neither); the review policy has `ReviewTest` and the ask `ReviewPromptTest`, and `AppUpdatesTest` drives the update reminder and *Update Codync* through Play's `FakeAppUpdateManager` |

## Different from the iPhone on purpose or by platform

- **Notification subtitle**: "Task complete" / "Response needed" / "Task failed" is the
  notification's sub text, which Android's conversation layout doesn't draw (`PushService.kt`).
- **Bots tile** refreshes when Quick Settings opens, not live (it picks its bot as the iPhone's control does:
  waiting for you, then working, then the most recent, `core/.../WidgetFeed.kt` `mostUrgentBot`).
- **Shared files**: Download saves the file to Downloads/Codync (the card says *Saved to Downloads*) where the
  iPhone opens its share sheet, since Android's holds no save; Share (card, voice note and Library menus, the picture
  viewer) is its own action, not offered while that file downloads. A Share whose chat was left mid-download skips
  the sheet (the card shows *Downloaded*); share copies are deleted after a day (`AppStoreFiles.kt`, `AttachmentFiles.kt`).
- **Pull to refresh** on the roster and in Computer management uses the chat's indicator; iOS uses the system one.
- **A task's thread** (`ThreadChat.kt`, the chat's form, as the iPhone's `ThreadChatView`): the same rules (`core/Work.kt`), with one
  known gap: a title the header has no room for gets no line under it, as [the iPhone's does](../features/work/in-the-apps.md#a-threads-page).
- **The saved conversation across updates**: the mirror is a database of every row paged in, stored as the
  computer sent it, so a new app or host version keeps all of it and takes the events again onto it, as the iPhone
  does with its cursor; Android also reads the bots again. When the host's store schema changes, Android still
  empties its chats and the catch-up fills them, where the iPhone refetches underneath what it shows: doing the
  same means marking the rows the computer sent again across restarts, left out while a schema change stays rare
  (`MirrorDatabase.setStamp`, [compatibility](../reference/compatibility.md)).
- **A cloud update that never lands**: the iPhone's 10-minute wait starts over when the app goes to the background;
  Android's runs on there (`cloudUpdateWaitRuns` in `AppStoreHostUpdate.kt`), so an update that landed meanwhile can
  still be reported as stalled, and its card shown until the computer answers again
  ([compatibility](../reference/compatibility.md#what-each-client-does)).
- **Shortcuts actions** (Open Live Mode, Send Text to Bot) are Apple App Intents; Android's counterparts are
  **Talk to Codync** in the app icon's shortcuts (the lead, by Settings → Shortcuts → Lead to call); sharing from
  another app is the same on both ([iOS Shortcuts](../features/ios-shortcuts.md), [share to a bot](../features/share-to-bot.md), `LiveShortcut.kt`).
- **Pasted text** in the message box isn't sent as `pasted` (the iPhone's `pastedInsertion`), so
  [memory](../features/context-and-memory.md) can take a document pasted there as the user's own words; text shared
  from another app is sent as `pasted` on both.
- **On-device voice**: languages other than English need Android 13+ and Android's on-device
  recognizer; it never falls back to online recognition (nor does the iPhone).
- **Jump to latest** is an opaque disc: it sits in the scrolling content, so there's no blur under it.
- **Dictation on device** stops at a pause, where the iPhone's goes on until its stop; Android's recognizer runs on the phone where it can (it tries the phone's own speech service once when that one lacks the language), otherwise the phone's own speech service.

## Shared deployment

The host accepts Android pairing (older hosts refuse it, and the app asks to update
Codync on the computer) and counts Android event streams as connected phones, so
pushes are held while one is open. The cloud accepts Android device records through
the `0004_android_devices.sql` migration, applied by hand to dev and, right after the 2.34.0 merge, to main on 2026-11-01
(the merge and `deploy:main` run no migrations, [migration log](../guides/environments-and-deployment/migration-log.md)).
The push Cloudflare Worker needs the matching Firebase
service account as an external secret; the client configuration contains no private key.

![Android roster](../screenshots/android-roster.png)

![Android account](../screenshots/android-account.png)
