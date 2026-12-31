---
description: Read when you ask what Google Play was given for the Android app, or which of its checks are still open.
---

# Android: the Google Play release

A part of [Android parity and acceptance](../android-app.md). The app is in production on Google Play since 2.49.1; how a release goes out is in [phone releases](../../guides/development/phone-releases.md#android-releases-google-play). An open box was never recorded as done.

## Contents

- [Before a Play release](#before-a-play-release)
- [Gates before merge into dev](#gates-before-merge-into-dev)

## Before a Play release

Set up on 2026-10-24 ([Android releases](../../guides/development/phone-releases.md#android-releases-google-play)): the
Play Console app with every App content declaration (Data safety included), the store listing in
en-US and zh-TW, the upload key and Play App Signing, the `codync-play` publisher, Firebase and the
relay's `FCM_SERVICE_ACCOUNT`, Clerk's Android redirects, and 2.24.0 on internal testing
(tester list `codync-testers`). The listing reuses the App Store's copy (its subtitle as the short
description) and the App Store screenshot deck's Android twin (`marketing/app-store-screenshots`,
Android tab: the same captions over Android captures, *Follow along in the status bar* in place of
the Dynamic Island) with its feature graphic, per language.

- [x] Closed test (track `alpha`, 12 testers for 14 days) and the production access it earns:
  granted in November 2026.
- [x] Account deletion inside the app: *Delete account* in the account sheet (2.35.0) deletes the
  Clerk user, whose webhook removes the rest. The web address Play asks for is
  `codync.dev/delete-account`.
- [ ] Reviewer access: pairing needs a computer, and signing in is optional (2.41.0). In App
  content → App access, say that the reviewer signs in with any Google account (no credentials
  needed), and link a way to a computer (a demo video of pairing and a chat, or a reusable demo
  host).
- [ ] The foreground service video Play asks for the microphone and media playback services
  (voice calls), if it asks when the release goes to review.
- [ ] Physical upgrade keeps the saved account, pinned keys, bots and history.
- [ ] Physical portrait/landscape/foldable, keyboard, large text and TalkBack.
- [ ] Provider sign-in/switching, failed sign-out and revocation.
- [ ] Push on a device with the official Firebase configuration (credentials verified with a
  dry-run send; no device delivery yet).
- [x] Set `MIN_HOST` to a release that ships Android support: 2.58.1 (`core/.../Compatibility.kt`).
- [x] Host release gating for Android: the release gate also waits for the version on Google
  Play's listing, as soon as the app has one
  ([holding releases](../../reference/compatibility.md#holding-releases-for-the-stores)).
- [ ] Move the default push relay URL into `apps/shared/Config/{dev,main}.plist` (iOS reads
  them as `AccountConfig.plist`), so the Android build stops parsing the iOS kit's
  `SharedStore.swift` and iPhone-only edits there stop counting as Android changes.
- [x] *Rate on Google Play* and *Report an issue* in the Settings tab, since 2026-10-31.
- [x] The rating invitation through Play's in-app review API, with the iPhone's policy
  ([review invitation](../../features/review-invitation.md)), since the app is on Google Play.
- [x] *Release to production* permission for `codync-play`, `PLAY_TRACK=production`, the production
  track's countries and the app's trader declaration with `codync.dev/terms` (2026-11-19).

## Gates before merge into dev

- [x] `./gradlew :core:test :design:testDebugUnitTest :app:testDebugUnitTest :app:assembleDebug :app:assembleDebugAndroidTest :app:assembleRelease :app:lintDebug` passes (CI runs it).
- [x] Every screen of [the coverage table](coverage.md) walked through on an API 36 emulator against a disposable host, in light and dark mode, side by side with the iOS simulator.
- [x] Live update and its status bar chip on an API 36.1 emulator.
- [x] `AppStore.kt` split by responsibility (clean-code size rule), undecodable events stop after one rewind and show *Update this app*, timeouts surface as errors.
- [x] Instrumentation suite run on an emulator (2026-11-01: 134 tests, all passing): through `am instrument`, because Gradle's connected run uninstalls the paired app, on an AVD with `hw.keyboard=yes` (`TerminalSurfaceTest` needs a hardware keyboard) and no System UI dialog in front; the `Live*` probes skip without their host.
