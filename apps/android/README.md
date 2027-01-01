# Codync Android

A native Kotlin/Compose phone client using the existing host's encrypted channel
and account APIs. It follows the iPhone app screen for screen (layout, wording,
motion and the Liquid Glass look), built from the iOS sources in
`apps/ios/Views` and `apps/ios/Kit/Sources/CodyncUI`. What's still missing is in the
[parity and acceptance checklist](../../docs/plans/android-app.md).

## Build

Our changes are built and tested in cloud CI, and Gradle refuses to start from a shell without a reason (Android
Studio may): [in the cloud](../../docs/guides/test-stack/in-the-cloud.md). The commands here are what CI runs, for
`--gradle '<tasks>'` of `tools/cloud-tests.mjs`, and for a fork, with `CODYNC_ANDROID_HERE='a fork'` in front.

Use JDK 21, Android SDK 37.2 (`platforms;android-37.2`) and Build Tools 37.0.0. Set `JAVA_HOME` and
`ANDROID_HOME`, or set `sdk.dir` in ignored `local.properties`.

```sh
cd apps/android
./gradlew :app:detekt :core:test :design:testDebugUnitTest :app:testDebugUnitTest :app:assembleDebug :app:lintDebug
./gradlew :app:assembleRelease
adb install -r -d app/build/outputs/apk/debug/app-debug.apk
```

Stop the old app before rebuilding. Upgrade with `adb install -r -d`, using the
original package and signing key; retain device data and identity (`-d` lets a debug
build from an older version replace a newer one). The checksum-pinned
Gradle wrapper is checked in. `versionName` follows `apps/project.yml` and
`versionCode` is derived from it (2.24.0 → 2024000). Feature PRs do not bump product versions.

A Kotlin compiler warning fails the build in every module (`allWarningsAsErrors`): fix it at
its root rather than `@Suppress` it. Deprecations stay warnings
(`-Xwarning-level=DEPRECATION:warning`): most arrive with an SDK or library bump, and a
replacement can behave differently on older Android versions, so move off one only when it
behaves the same on every supported version. Other warnings a bump brings (nullability,
parameter names, opt-ins) fail the build and are fixed in that bump.

Release builds are signed with the Google Play upload key when `codyncUploadKeystore`
and `codyncUploadKeystorePassword` are set (`codync.local.properties` or `-P`), and stay
unsigned otherwise. `./gradlew :app:bundleRelease` makes the bundle Play takes; releases
reach Play through the `Submit Android` workflow ([Android releases](../../docs/guides/development.md#android-releases-google-play)),
with the release notes in `WhatsNew.md` here.

## Account and push configuration

A clean checkout builds `com.pokai.Codync.android.dev` (Codync Dev) or
`com.pokai.Codync.android` (Codync). Debug/release read their account configuration from
`apps/shared/Config/dev.plist` and `main.plist`. The default push relay comes from
`CodyncKit/Client/SharedStore.swift`.

Firebase client configuration is deployment-specific and excluded from Git (the
official one comes from the `codync-auth` Firebase project: a CI secret, and
`codyncGoogleServicesFile` locally). Without it the app builds, pairs and chats;
Account and State explain that push is unavailable. It does not request notification permission or schedule FCM
registration in that configuration. Foreground task status remains available.

For a private deployment, create ignored `apps/android/codync.local.properties`.
Override cloud, Clerk and push relay **together**; partial tuples fail the build.
Command-line Gradle properties take precedence over this file.

```properties
codyncApplicationId=com.example.codync
codyncAppName=Codync Local
codyncCloudUrl=https://cloud.example.com
codyncClerkPublishableKey=YOUR_MATCHING_CLERK_PUBLISHABLE_KEY
codyncPushRelayUrl=https://push.example.com
codyncGoogleServicesFile=/absolute/path/to/google-services.json
```

The Firebase client file must contain the final package names, including `.dev`
for debug. Its matching service account belongs only in the push Worker's
`FCM_SERVICE_ACCOUNT` secret, never in the app. Before installing a private APK,
check its generated `BuildConfig`, package, Firebase project and certificate
against the saved deployment configuration. Compilation alone does not verify
which backend the app will use.

## Pair and use

Run `codync-host pair` on the computer and scan its code or paste the resulting
`codync://pair` link (`codync-dev://pair` for Codync Dev, which pairs only with a
development host). A link opened from outside the app asks first. Setup shows the Mac and Linux install paths, as on iOS. Pairing links
and one-time codes remain in memory. Account login discovers computers; each
host must still approve access.

Pair as many computers as you like, as on the iPhone: `AccountStore` keeps one
`AppStore` (link, mirror, drafts) per computer, and the roster shows a heading per
computer once there are several. Accounts have separate device keys, mirrors,
files, image caches and composer drafts.

Remote screen negotiates incremental ICE with hosts and helpers that advertise
support. It exchanges offers and answers while candidates are still gathering,
buffers candidates until the answer is installed, and keeps established media
running through a brief signaling disconnect. Older hosts and helpers continue
using complete SDP.

The roster shows activity, notification dots, groups, pin/hide actions and sections
(Move to section in a bot's menu; tap a section's header to fold it on this phone, touch and hold it to rename or remove it; bots in none sit under a "Bots" label);
touch and hold a bot, then move it, to reorder within its section (the order syncs through the host). What a row says: [the bot list](../../docs/design/ui-conventions/phone-navigation.md#the-bot-list).
Cached bots remain readable offline, faint while their computer can't be reached. An
unreachable computer is distinguished from an empty online roster. Chat supports
final replies, Markdown/code, permissions, reactions, quote replies (touch and hold a
message, then Reply; Select Text there replies to the part of it you select) and history. A bot's work away from
its chat ([event box](../../docs/features/work/in-the-apps.md)) shows as one capsule above the composer; its text opens the bot's
details, whose Details page lists its threads (the sessions running now), its event box (what waits), what it does
later and what ended recently. A row there pushes its task's thread inside the sheet
(back returns to the details): where it works, what its thread did, and a text composer for the bot's own tasks, whose waiting messages
offer Send now and Remove as a chat's do. The thread's transcript is held in memory per thread and never in the chat or the mirror.

Text and private attachment drafts survive process death separately for each bot. Sends retain their nonce through durable queue commit and retry.
Uncertain sends require explicit retry with the same ID. Text can wait in the
encrypted relay mailbox; files require a live computer. Files are capped at 100 MiB each and uploaded in 384 KiB chunks. Sharing
uses a temporary copy rather than exposing the private cache.

## Ownership and storage

- `app`: Compose screens, Android lifecycle, Keystore-wrapped identity,
  account-scoped storage, files, notifications and widgets.
- `core`: JVM models, crypto, pairing, RPC and transport. The host retains bot,
  agent, memory, routine, connector and other product logic.
- `design`: Codync's design system on Android, mirroring CodyncUI: `Palette`,
  `Type` (Inter, since SF Pro ships only on Apple platforms), `Motion`, glass
  (`Glass.kt`, Kyant backdrop: blur, lens refraction and highlight standing in for
  Liquid Glass), sheets, menus, dialogs, controls and avatars. `Symbol("sf.name")`
  draws the Material Symbols Rounded stand-in for each SF Symbol the iOS app names
  (`python3 tools/symbols.py` regenerates them; SF Symbols may not ship on Android).
  Screens use these components, `Text` included, never Material widgets, and each
  component looks as much like its iOS counterpart as it can, iOS's system ones
  included ([Android looks like iOS](../../docs/design/ui-conventions.md#android-looks-like-ios)).

Every tab stays composed (`TabLayer` in `MainTabs.kt`), so what takes Back asks whether its tab shows
(`LocalTabShown`): a hidden tab's pages leave Back to the tab on the screen (`NavStack`), and its sheets,
dialogs and menus close as it hides (`OverlayCloses`). What a page turned on is let go of there as well
(`OnLeave`, iOS's `onDisappear`; a plain `onDispose` doesn't run there): its camera card closes, its dictation and voice
note stop, and a field lets go of the keyboard (`TabLayer`), as when a notification opens a page on another tab.

The device's Ed25519 and X-Wing push seeds (`IdentityRecord`) use Android Keystore
AES-GCM wrapping; no global crypto provider is replaced. Local data is excluded from backup and device transfer.
The mirror commits updates, send reconciliation and the event cursor together.
It loads only a window of each chat into memory (`Residency`); older rows stay on disk
until the reader scrolls back ([chat messages](../../docs/features/chat-messages.md)).
Context retirement joins writers before changing identity or closing databases.
A changed host identity produces an error rather than silently trusting new keys.

Direct HTTP/WebSocket connections use Codync's encrypted channel. Cloud URLs
require HTTPS. Minimum API is 29 and target API is 36; declared minimums do not
establish device acceptance. Targeting API 37 requires local-network permission
work.

## Validation

```sh
./gradlew :app:assembleDebugAndroidTest
./gradlew :app:connectedDebugAndroidTest
```

CI runs both on every pull request that touches the app or the host, and every
night on `dev` (`.github/workflows/android-e2e.yml`): the instrumented suite through
`am instrument` (`tools/ci-android-instrumented.sh`), with the `Live*` suites
and the tests `tools/ci-android-instrumented-skip.txt` lists skipped, and every Maestro flow CI can run on six emulators
([phones in CI](../../docs/guides/test-stack/phones-in-ci.md)).

On a branch, `node tools/cloud-tests.mjs --instrumented <Class>` runs one of them. The suite includes local reset and
credential fixtures: do not run it against a personal phone's
saved accounts. Mutating live suites require `fixtureComputerId` matching an
isolated fake-agent host. Shared vectors come from
[remote-relay-vectors.json](../../docs/reference/fixtures/remote-relay-vectors.json).

`LiveChatTest` uses `liveHost=true` and a bot named `Android chat acceptance`
running [fake_agent.py](../../host/tests/fake_agent.py). `LiveDraftTest` uses `draftPhase=prepare` and `restore` with an OS process
stop between phases. File acceptance verifies a multi-chunk round trip byte for
byte. `LiveRosterTest` offers separately opted-in read-only inspection of an
existing connection; it is not the ordinary reset suite.

The emulator-only `-PcodyncReleaseTests=true` variant signs an R8 acceptance build
with the debug key; ordinary release builds take only the upload key. Its
`VoiceReleaseRunner` checks the minified WebRTC offer, Vosk speech and the widgets; the widget
stage needs exactly one paired computer, the fixture `9ESVKkTXlLyIExxnW7-PIg`. CI compiles the
variant on `dev` and `main`; run it on the emulator by hand, with
[a reason](../../docs/guides/test-stack/in-the-cloud.md#android-on-this-computer-after-all). Physical camera,
keyboard/TalkBack, provider login, background push, voice and release acceptance
are separate [checklist](../../docs/plans/android-app.md) gates.

## Dependencies and assets

Versions are pinned in [libs.versions.toml](gradle/libs.versions.toml). Terminal
packages, hashes and MIT notices are in
[vendor-manifest.json](app/src/main/assets/terminal/vendor-manifest.json).
`python3 tools/vendor-terminal.py` regenerates them from integrity-checked npm
archives using pinned esbuild. The terminal exposes only a constrained bridge
and explicit HTTP links. Vosk/JNA and the checksum-verified English model have
notices in [voice-manifest.json](app/src/main/assets/licenses/voice-manifest.json).
That speech prototype does not establish full voice parity.

AndroidX, Compose, CameraX, Glance, WorkManager, Firebase, Play app update
and desugaring artifacts come from Google Maven. Other dependencies use the configured repositories.
AndroidX native libraries, Vosk and JNA are upstream artifacts; no custom native
crypto or camera library is introduced. WebRTC comes from the webrtc-sdk build of libwebrtc.

| Dependency | Version | Source/license and role |
| --- | --- | --- |
| Gradle | 9.9.4 | [Gradle](https://gradle.org/releases/), Apache-2.0; checksum-pinned wrapper |
| Android Gradle plugin | 9.5.3 | [Compatibility](https://developer.android.com/build/releases/agp-9-5-0-release-notes), Apache-2.0; SDK 37.2 build |
| Kotlin and Compose compiler | 2.5.0 | [Kotlin](https://kotlinlang.org/docs/releases.html), Apache-2.0 |
| Compose BOM | 2026.12.00 | [AndroidX](https://developer.android.com/develop/ui/compose/bom/bom-mapping), Apache-2.0; UI components |
| AndroidX Activity / Lifecycle | 1.12.2 / 2.10.0 | [AndroidX](https://developer.android.com/jetpack/androidx/releases), Apache-2.0; platform lifecycle |
| Coroutines / serialization | 1.11.0 / 1.13.0 | [Kotlin libraries](https://github.com/Kotlin), Apache-2.0; concurrency and JSON |
| OkHttp | 5.5.1 | [Square](https://square.github.io/okhttp/), Apache-2.0; WebSockets and test server |
| Bouncy Castle | 1.87 | [BC Java](https://www.bouncycastle.org/download/bouncy-castle-java/), [BC license](https://www.bouncycastle.org/licence.html); lightweight Ed25519, X-Wing (ML-KEM-768 + X25519), ChaCha20-Poly1305 |
| JUnit / AndroidX Test | 4.13.2 / runner 1.7.0 / ext 1.3.0 | [JUnit](https://junit.org/junit4/), EPL-1.0; [AndroidX Test](https://developer.android.com/training/testing), Apache-2.0 |
| CommonMark and GFM extensions | 0.33.0 | [CommonMark Java](https://github.com/commonmark/commonmark-java), BSD-2-Clause; selectable Markdown, tables and strikethrough |
| Coil | 3.7.0 | [Coil](https://github.com/coil-kt/coil/releases/tag/3.7.0), Apache-2.0; bounded image loading and caching |
| Java API desugaring | 2.1.5 | [Android desugaring](https://developer.android.com/studio/write/java11-default-support-table), GPL-2.0 with Classpath Exception; CommonMark runtime support |
| Clerk Android | 1.5.3 | [Clerk SDK](https://github.com/clerk/clerk-android), MIT; native account sessions and browser/provider authentication |
| Firebase BOM / Google Services plugin | 35.3.0 / 4.6.0 | [Firebase Android](https://firebase.google.com/support/release-notes/android), Apache-2.0; FID registration and data-only FCM delivery |
| Play app update | 2.1.0 | [Play Core](https://developer.android.com/guide/playcore), [Play Core SDK Terms](https://developer.android.com/guide/playcore#license); the update notice and reminder |
| WorkManager | 2.12.0 | [AndroidX Work](https://developer.android.com/jetpack/androidx/releases/work), Apache-2.0; bounded background registration retries |
| Glance | 1.2.0 | [AndroidX Glance](https://developer.android.com/jetpack/androidx/releases/glance), Apache-2.0; responsive native app widgets |
| CameraX | 1.6.2 | [AndroidX Camera](https://developer.android.com/jetpack/androidx/releases/camera), Apache-2.0; lifecycle-bound preview/analysis, minimum API 23, optional camera permission |
| ZXing Core | 3.6.0 | [ZXing releases](https://github.com/zxing/zxing/releases/tag/zxing-3.6.0), Apache-2.0; bundled Java QR decoding without a network/model download |
| xterm / fit / web-links | 6.0.0 / 0.11.0 / 0.12.0 | [xterm.js](https://github.com/xtermjs/xterm.js/tree/6.0.0), MIT; bundled terminal rendering and explicit HTTP links, with each license included in the assets |
| Vosk Android / English model | 0.3.75 / small-en-us-0.15 | [Vosk](https://github.com/alphacep/vosk-api), Apache-2.0; bundled offline recognition and checksum-pinned model |
| JNA | 5.18.1 | [Java Native Access](https://github.com/java-native-access/jna/tree/5.18.1), Apache-2.0 option with notice; native speech binding |
| WebRTC (webrtc-sdk) | 150.7871.10 | [webrtc-sdk/android](https://github.com/webrtc-sdk/webrtc), BSD-3-Clause; remote screen video and input channels, OpenAI Realtime voice |
| Kyant backdrop / shapes | 2.0.2 / 1.2.1 | [AndroidLiquidGlass](https://github.com/Kyant0/AndroidLiquidGlass), Apache-2.0; glass blur, lens and highlight (RenderEffect API 31+, RuntimeShader API 33+), continuous-corner shapes |
| Inter | 4.x variable | [Inter](https://rsms.me/inter/), OFL-1.1; the app's type face in `design/src/main/res/font` |
| Octicons (`pull_*` drawables) | upstream SVGs | [Octicons](https://github.com/primer/octicons), MIT; a thread's pull request glyphs (see NOTICE) |
| Material Symbols Rounded | upstream SVGs | [Material Design Icons](https://github.com/google/material-design-icons), Apache-2.0; vector stand-ins for SF Symbols |
| esbuild (asset regeneration only) | 0.28.2 | [esbuild](https://esbuild.github.io/api/#target), MIT; transforms newer syntax for older WebViews, never included as an APK binary |
