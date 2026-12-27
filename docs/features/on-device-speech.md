---
description: Read when working on On device dictation or calls on the iPhone or the Mac (Apple's speech recognizers), to find the page you need.
---
# On-device speech

How the iPhone and the Mac turn speech into text for **On device** [dictation and calls](voice-call.md), with Apple's
recognizers. Android has its own ([voice call](voice-call.md#on-device-voice)); Linux and Windows have none; the
terminal UI has no microphone.

| When you … | Read |
| --- | --- |
| change which recognizer hears a language, or someone's language is missing or wrong | [Languages](on-device-speech/languages.md) |
| change the download of a language's model, or what shows meanwhile | [Speech models](on-device-speech/models.md) |
| see words come late, twice, in the wrong script or not at all, or a call that sends too soon | [From sound to words](on-device-speech/listening.md) |
| work on the Mac's `codync-speech`, or speech on a Mac before macOS 26 or with Intel | [The Mac's helper](on-device-speech/mac-helper.md) |
| test any of it, on a stand-in, a recording or a real iPhone | [Checking it](on-device-speech/checking.md) |
| wonder why these recognizers, and how good they are | [How they compare](on-device-speech/comparison.md) |

| Where | What |
| --- | --- |
| `apps/speech-apple/` | `CodyncSpeech`, the Swift package both use: which recognizer hears a language, its model, sound to words, pauses, Chinese and Japanese script |
| `apps/ios/Kit/Sources/CodyncUI/Call/OnDeviceSpeech.swift` | The iPhone's use of it, for `Chat/Dictation.swift` and `Call/OnDeviceEngine.swift` |
| `apps/desktop/native/speech-macos/` | `codync-speech`, the Mac's helper: the microphone, and Apple's older recognizer |
| `apps/desktop/src/main/speech.ts` | Runs the helper for one window at a time |

What holds everywhere:

- Apple's newer recognizers (`SpeechAnalyzer`, from iOS 26 and macOS 26) run entirely on the device and need the
  microphone's permission only, not Speech Recognition's. The older one, `SFSpeechRecognizer`, is left in the Mac's
  helper alone, for the Macs that can't use them.
- Nothing looks like listening before the microphone's first sound: a language's model may have to be downloaded first.
- The analytics are `on_device_speech` and `speech_model_download` ([events](../reference/analytics-events.md)): never
  the words or the language.
