---
description: Read before you bring CallKit back to the iPhone's voice calls, or when you ask why it was taken out.
status: dropped
updated: 2026-12-28
---

# CallKit for voice calls

**Dropped:** on 2026-10-25, built for 2.26.0 as part of stage 4 of [voice calls owned by the host](voice-architecture.md) and taken out before release; the reason is not recorded. The iPhone app keeps its own audio session, and the call shows in the bot's Live Activity: [the call outside the app](../features/voice-call.md#the-call-outside-the-app).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [What it did](#what-it-did)
- [What review found and fixed in it](#what-review-found-and-fixed-in-it)
- [Not verified](#not-verified)
- [Bringing it back](#bringing-it-back)

## Goal

A Codync call behaves like a phone call on the iPhone: it shows on the Lock Screen and in the Dynamic Island, and ends or mutes from there and from AirPods.

## Decided

- 2026-10-25: CallKit owns the audio session while it runs the call; the engines neither activate nor deactivate it, and OpenAI's WebRTC audio follows CallKit's activation. Why: otherwise a reconnect or an engine switch deactivated the session under the call.
- 2026-10-25: CallKit refusing, resetting or ending a call before it connected leaves the call going on without it. Why: the Simulator ends every CallKit call at once, which closed the whole call.
- 2026-10-25: Off where the storefront is mainland China. Why: CallKit isn't allowed in apps offered on that App Store.
- 2026-10-25: Take CallKit out and go back to the app's own audio session; the Live Activity's call state and Android's call notification stay. Why: not recorded.

## Parts

| Part | State | Pull request |
|---|---|---|
| CallKit for the iPhone's calls | dropped | built in `9b6b9edeeb` and `1ecd835351`, taken out in `4f8fe44a58` |

## Open decisions

None.

## Not doing

- CallKit itself, until someone [brings it back](#bringing-it-back).

## What it did

- **The call as a phone call**: one `CXProvider` (audio only, one call group, `includesCallsInRecents = false`,
  generic handle) reported each Codync voice call as an outgoing call to the bot (the handle was the bot's name),
  connecting at once and connected when the engine reached ready (`reportOutgoingCall(connectedAt:)`). It showed on the
  Lock Screen and in the Dynamic Island.
- **System actions**: ending it from the Lock Screen, the Dynamic Island, AirPods or by answering another call
  (`CXEndCallAction`) hung up the Codync call; `CXSetMutedCallAction` synced both ways with the call bar's mute; a phone
  call holding it (`CXSetHeldCallAction`) paused the engine the way an audio interruption does (a `callHeld`
  notification into `AudioSessionEvents`), and off hold it resumed once CallKit had activated the audio session again.
- **CallKit owned the audio session**: the call view waited for `provider(_:didActivate:)` before starting the engine,
  at most 1.5 s (`CallKitCall.audioTimeout`; the activation never comes on the Simulator). The engines set the
  category but neither activated nor deactivated the session while CallKit ran the call (`CallAudioSession.systemRuns`).
- **OpenAI's WebRTC audio** followed CallKit's activation: `RTCAudioSession.useManualAudio = true` while CallKit ran the
  call, `audioSessionDidActivate`/`DidDeactivate` and `isAudioEnabled` from the provider's activate/deactivate, so a
  reconnect or an engine switch didn't deactivate the session under the call.
- **Fallback**: CallKit refusing the call, resetting, or ending it before it got audio or connected (the Simulator does
  this to every call) left the call going on without it, on the app's own audio session.
- **Mainland China**: CallKit isn't allowed in apps offered on mainland China's App Store, so it stayed off when the
  storefront was `CHN` (`Storefront.current`; without one, the region `CN`): `SystemCallPolicy`.
- **Background mode**: `voip` in `UIBackgroundModes` (`apps/ios/Resources/Info.plist`); without it CallKit refused
  calls as unentitled. App Review may ask about it.

Code: `apps/ios/Kit/Sources/CodyncUI/Call/SystemCall.swift` (`SystemCallPolicy`, `CallKitCalls`, `CallKitCall`), the
CallKit wiring in `CallView.swift` (start, `audioReady`, `connected`, `setMuted`, `end`), `CallAudioSession`'s
CallKit half in `CallAudio.swift`, tests in `CodyncUITests/SystemCallTests.swift`.

## What review found and fixed in it

- OpenAI's WebRTC activated and deactivated the session CallKit owned, so a reconnect could leave the call's audio
  dead after a hold: fixed with WebRTC's manual audio (above).
- Taken off hold before CallKit gave the audio back, the engine resumed on an inactive session: it waited for the
  activation.
- The first build closed the whole call when the Simulator's CallKit ended it at once (a `00:00` line): CallKit ending
  a call that never connected became "go on without it".

## Not verified

On a physical iPhone: the system call UI, ending and muting from it and from AirPods, holds from a real phone call,
and OpenAI under CallKit. The Simulator ends every CallKit call right after it starts.

## Bringing it back

- Added in `9b6b9ede` (feat(apps): calls show on the Lock Screen, in the Dynamic Island and in the notification) and
  `1ecd8353` (fix(apps): calls keep their audio and Live Activity under CallKit).
- Taken out in `4f8fe44a58` (fix(ios): take CallKit out of voice calls, keep the Live Activity).
  Reverting it restores the code, the `voip` background mode, the tests and the docs.
- Before shipping it: walk the list under "Not verified" on a phone, and expect App Review to ask about `voip`.
