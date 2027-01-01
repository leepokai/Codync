---
description: Read before testing on-device dictation or calls on the iPhone or the Mac, with a stand-in, a recording or a real iPhone nobody speaks to.
---
# Checking on-device speech

| What | How |
| --- | --- |
| Choice, languages, pauses, drafts, script, the helper's events | `swift test --package-path` with `apps/speech-apple`, then `apps/desktop/native/speech-macos` |
| Apple's recognizers, on speech the Mac says into a file | The same run (`AppleRecognizerTests`), on a Mac with macOS 26 that has them; it skips on others, a virtual Mac included |
| The Mac app's screens: words, a model on its way, no internet, a call | `apps/desktop/e2e/on-device-speech.spec.ts`, on a stand-in for the helper (`speech-helper-stand-in.mjs`). It skips off macOS, so CI runs it on release pull requests and at night only |
| The Mac app without packaging it (`npm run dev`) | Build the helper first: `swift build -c release --package-path apps/desktop/native/speech-macos`. Only on a Mac with the newer recognizers: the older one asks for Speech Recognition, and macOS stops the helper then, because the dev Electron has no text for that question. There, use a packaged build (`npm run dist:mac:dev`) |
| The Mac app on Apple's recognizers, with a recording for a microphone | Start the app with `CODYNC_SPEECH_AUDIO=<file>` in its environment: the helper hears that file, then silence, each time it starts. In a call with a real bot it answers itself for ever: use a scripted agent |
| The iPhone app's screens, the same ones | `apps/maestro/on-device-speech.yaml`. The Simulator has none of the recognizers, so the flow launches the app with a stand-in, Debug builds only (`-speechStandIn words`, `download`, `offline` or `language`: `SpeechStandIn.swift`). `dictation-send.yaml`, with a provider, takes its microphone from it too, and `call-across-tabs.yaml` a model that never comes, so its calls hear nothing |
| Apple's recognizers on a real iPhone, with nobody speaking | [Below](#on-a-real-iphone) |
| The helper as the released app has it | `speech-macos.yml`, on a [release pull request](../../guides/test-stack/ci-jobs.md#macos-only-on-release-pull-requests): the two packages' tests and the universal build with the release's Xcode, whose Swift can refuse what a newer one takes, then that build started on macOS 15, where it must list the older recognizer's languages and hear a sentence |
| The Mac app before macOS 26 | A virtual Mac on macOS 14 or 15 ([below](#on-an-older-macos)) |

The microphone itself, AirPods and a phone call need a person with the device, and none of them was tried when the
recognizers were replaced (December 2026). A recording was heard to its end on an iPhone that had locked itself.

## On an older macOS

No macOS 14 is left among GitHub's runners, and nobody's own Mac should be set up for this. A throwaway virtual Mac does:
[Tart](https://tart.run) runs `ghcr.io/cirruslabs/macos-sonoma-base` and `macos-sequoia-base` without installing anything
(`tart` from its release, `TART_HOME` in a scratch folder), and System Integrity Protection is off in them, so a
permission can be written into `TCC.db`.

- A virtual Mac never has the newer recognizers, so on any macOS the older one hears there.
- It has no microphone: `brew install --cask blackhole-2ch` in it gives one that hears whatever `afplay` plays, with
  BlackHole as both the input and the output. `blackhole-16ch` is a second one, to change to in the middle of a sentence
  (`switchaudio-osx`); play it a stereo recording, since a mono one lands on its third input.
- On macOS 15 it hears US English on the Mac itself, and German and Japanese from their second use on; nothing so on macOS
  14. Use both, since Apple's servers [behave otherwise](mac-helper.md#the-older-recognizer).
- The network goes and comes with `sudo ifconfig en0 down` and `up`.
- macOS's speech service starts cold after `sudo killall assistantd` and a wait of 10 s: macOS starts it again no sooner.
- On a busy computer it stands still again and again, for up to seconds: the microphone loses sound, or the stop comes
  before all of the recording was heard. A short timer in it that comes late shows when. Hear a sentence that came out short
  again before you believe it.

## On a real iPhone

A Debug build launched with `-speechCheck <file>` hears that recording as a call does, and prints its languages, the
model's download and every event with its time (`SpeechCheck.swift`):

```sh
xcrun devicectl device copy to --device <udid> --domain-type appDataContainer --domain-identifier com.pokai.Codync.ios.dev \
  --source zh.wav --destination tmp/zh.wav
xcrun devicectl device process launch --console --terminate-existing --device <udid> com.pokai.Codync.ios.dev -- \
  -speechCheck zh.wav -callLanguage zh-TW
```
