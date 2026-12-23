# On-device speech

How the iPhone and the Mac turn speech into text for **On device** [dictation and calls](voice-call.md), with Apple's
recognizers. Android has its own ([voice call](voice-call.md#on-device-voice)); Linux and Windows have none; the
terminal UI has no microphone.

| Where | What |
| --- | --- |
| `apps/speech-apple/` | `CodyncSpeech`, the Swift package both use: which recognizer hears a language, its model, sound to words, pauses, Chinese and Japanese script |
| `apps/ios/Kit/Sources/CodyncUI/Call/OnDeviceSpeech.swift` | The iPhone's use of it, for `Chat/Dictation.swift` and `Call/OnDeviceEngine.swift` |
| `apps/desktop/native/speech-macos/` | `codync-speech`, the Mac's helper: the microphone, and Apple's older recognizer |
| `apps/desktop/src/main/speech.ts` | Runs the helper for one window at a time |

## Which recognizer

`SpeechCatalog` picks, by one rule on both: `SpeechTranscriber` where the device has it and it has the language, else
`DictationTranscriber` (the system dictation's models). Both come with iOS 26 and macOS 26 (`SpeechAnalyzer`), run
entirely on the device, and need the microphone's permission only, not Speech Recognition's. The language setting
(`callLanguage`) lists what they hear, which depends on the device more than on its system (December 2026):

| Device | `SpeechTranscriber` | `DictationTranscriber` | Together |
| --- | --- | --- | --- |
| iPhone 18 Pro Max on iOS 27, a Mac with M6 on macOS 27.2 | 45 | 54 | 68 |
| A Mac with Apple silicon on macOS 26.5 (a published list) | 30 | the same 54 | 54 |
| A virtual Mac, which has no `SpeechTranscriber`, on macOS 26 or 27 | – | 20 | 21, with `zh-TW` (below) |

An iPhone 11 or SE (2nd generation) has no `SpeechTranscriber` either; how many languages the other one has there
wasn't measured. A Mac without it uses neither, but the older recognizer (below).

- A saved setting is matched however it was written (`zh_TW`, `zh-Hant-TW` and `zh-TW` are one language). One no
  recognizer has follows the system's languages, first to last. Shanghainese (`wuu-CN`) is the only one Apple's older
  `SFSpeechRecognizer` had and these lack everywhere.
- **A language only newer devices have** (Dutch, Polish, Thai and 17 more: `SpeechCatalog.onNewerDevices`) isn't heard
  as the next one, which would write nonsense. The iPhone says it can't recognize it and to pick OpenAI or Gemini, and
  the settings keep showing it.
- `SpeechTranscriber(locale:)` ends the process for a locale it doesn't have, so only locales it named itself are asked for.
- **The Mac's older recognizer**, `SFSpeechRecognizer` (`OlderRecognizer.swift`), hears every language on a Mac without
  `SpeechTranscriber`: before macOS 26, which has no `SpeechAnalyzer`, and with Intel. There `DictationTranscriber` lists
  the 20 languages too, but none of the five tried would install its model ("asset unavailable after attempted download"),
  where a virtual Mac with Apple silicon and the same macOS 26.7.3 took 20 s for each. Nothing outside the helper can
  tell, except by `engine` in the analytics. It asks for Speech Recognition, needs Siri or Dictation on, uses Apple's
  servers for a language it can't recognize on the Mac (every one, with Intel), and has no model to download. After a
  pause it starts its transcript over with no final result; `SpeechSegments` keeps the words before.

## The language's model

The system downloads a language's model for the first dictation or call in it (7 to 40 s here), shares it between apps
and updates it; it doesn't count toward the app's size. Until it is here nothing can be heard, so nothing looks like
listening. The recording pill has an X and reads "Getting ready… 42%"; the iPhone's, whose row is short, reads "42%", and
the empty message box "Getting ready…". A call's bar says "Getting English (United States) speech ready… 42%". The X, or
hanging up, stops the download. Stopping or sending instead leaves it to finish for the next time.

- Failures say what to do: no internet (`offline`), or a download that failed (`download`: the system tries again later
  by itself).
- Only no longer asking for the language (`AssetInventory.release`) stops a download: cancelling the task or its
  progress doesn't, nor does ending the process. Two that wait for the same language share one download.
- An app may ask for a few languages at once (5 here), so getting one ready lets the others go. Their models stay on
  the device, and are ready again in about 0.04 s.

## From sound to words

The client owns the microphone and hands over 16 kHz mono PCM16 with its level (`MicTap`), so a recording does as
well. `SpeechListener` says `started` with the first sound, then `heard` (the words so far, whose last ones may still
change), `said` (all of them) and `failed`.

- **Drafts and final words.** A recognizer reports drafts, which the next report replaces, then final words, which stay
  (`Transcript`). `SpeechTranscriber` reports about once a second, so words appear in steps of about a second, the first
  ones 1 to 2 s after speaking starts. `DictationTranscriber` reports sooner.
- **A call's pause** (1, 1.5 or 2.5 s) ends what's being said, and the next words start a new message. The recognizers
  can't tell when someone stops: `SpeechDetector` gave nothing, and a report a second is too coarse. So
  `PauseDetector` goes by the microphone's level against the quiet around it, and where the voice doesn't stand out
  (constant noise), by no new words for the pause plus a second. No sound is lost between two messages.
- **The end** (the pill's stop, a send) closes the microphone and waits for the last words: 26 to 135 ms.
- **A recognition that stops by itself** starts again and keeps its words. Three in a row that stop within 2 s end it
  (`recognition`).
- **Another microphone** (AirPods) or an interruption: the engine starts again on the new one with the words kept.
  A call pauses for an interruption ([phases and recovery](voice-call.md#phases-and-recovery)); dictation ends as with
  its stop.
- **Traditional Chinese.** `SpeechTranscriber` writes it by swapping its Simplified characters one by one, which gets
  those with two forms wrong (隻是, 字典裏). Codync asks for the Simplified twin (`zh-CN` for `zh-TW`, `yue-CN` for
  `zh-HK`), which hears the same words, and converts them (`SpeechScript`): the system's conversion, which goes by
  phrase, plus rules for what it still gets wrong. On 25,000 sentences about 5 characters in 10,000 stay wrong, against
  16 with the system's conversion alone. A device whose `DictationTranscriber` has no `zh-TW` gets it the same way:
  Apple's own match for it there is sometimes `zh-HK`, which is Cantonese.

## How it compares

Errors in percent (words in English, characters in Chinese, words and characters when mixed), measured on a Mac
(M6, macOS 27.2) in December 2026. *Old* is `SFSpeechRecognizer` through Apple's servers, which the iPhone's app used
where the phone had no model of its own; *dictation* is `DictationTranscriber`.

| Recordings | Clips | Old | Dictation | `SpeechTranscriber` |
| --- | --- | --- | --- | --- |
| English, read (LibriSpeech) | 40 | 7.6 | 7.1 | **2.5** |
| Chinese, read (Common Voice, Taiwan) | 40 | 8.5 | 9.0 | **6.6** |
| Chinese, read, another draw | 120 | – | 7.2 | **6.0** |
| Chinese, conversation (ASCEND) | 80 | – | 10.9 | **3.2** |
| Chinese with English words, conversation (ASCEND) | 40 | 23.9 | 23.2 | **16.9** |
| Chinese with English words, another draw | 100 | – | 27.5 | **16.3** |

`SpeechTranscriber` also wrote punctuation in nearly every clip (the others in 10 to 55%) and left out fewer words
(0 to 4%, the others up to 9%). It did worse than both on two of the Mac's robotic Chinese voices (`say -v Reed`,
`-v Shelley`), which nobody speaks like.

## The Mac's helper

`main/speech.ts` starts `codync-speech` for each dictation, and in a call from one reply to the next; it prints one JSON
event a line (`src/shared/speech.ts`). `--locale` is the saved language, `--pause` a call's pause; `--languages <setting>`
prints the languages and the one that setting is. SIGTERM closes the microphone and ends it once the last words are out;
SIGINT stops a model's download too; it ends when the app quits. It serves one window at a time
([dictation](voice-call.md#dictation)).

It runs on macOS 14 and later as one universal binary: what needs macOS 26 is linked weakly.

## Checking it

| What | How |
| --- | --- |
| Choice, languages, pauses, drafts, script, the helper's events | `swift test` in `apps/speech-apple` and `apps/desktop/native/speech-macos` |
| Apple's recognizers, on speech the Mac says into a file | The same run (`AppleRecognizerTests`), on a Mac with macOS 26 that has them; it skips on others, a virtual Mac included |
| The Mac app's screens: words, a model on its way, no internet, a call | `apps/desktop/e2e/on-device-speech.spec.ts`, on a stand-in for the helper (`speech-helper-stand-in.mjs`) |
| The Mac app on Apple's recognizers, with a recording for a microphone | Start the app with `CODYNC_SPEECH_AUDIO=<file>` in its environment: the helper hears that file, then silence, each time it starts. In a call with a real bot it answers itself for ever: use a scripted agent |
| The iPhone app's screens, the same ones | `apps/maestro/on-device-speech.yaml`. The Simulator has none of the recognizers, so the flow launches the app with a stand-in, Debug builds only (`-speechStandIn words`, `download`, `offline` or `language`: `SpeechStandIn.swift`) |
| Apple's recognizers on a real iPhone, with nobody speaking | Below |
| The helper as the released app has it | `speech-macos.yml`, on a [release pull request](../guides/test-stack.md#macos-only-on-release-pull-requests): the two packages' tests and the universal build with the release's Xcode, whose Swift can refuse what a newer one takes, then that build started on macOS 15, where it must list the older recognizer's languages |

A Debug build launched with `-speechCheck <file>` hears that recording as a call does, and prints its languages, the
model's download and every event with its time (`SpeechCheck.swift`):

```sh
xcrun devicectl device copy to --device <udid> --domain-type appDataContainer --domain-identifier com.pokai.Codync.ios.dev \
  --source zh.wav --destination tmp/zh.wav
xcrun devicectl device process launch --console --terminate-existing --device <udid> com.pokai.Codync.ios.dev -- \
  -speechCheck zh.wav -callLanguage zh-TW
```

The microphone itself, AirPods, a phone call and a locked screen need a person with the phone.
