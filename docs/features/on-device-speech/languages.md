---
description: Read when changing which of Apple's recognizers hears a language on the iPhone or the Mac, or when a language is missing from the setting or not heard.
---
# Which recognizer hears a language

`SpeechCatalog` (`apps/speech-apple`) picks, by one rule on the iPhone and the Mac: `SpeechTranscriber` where the device
has it and it has the language, else `DictationTranscriber` (the system dictation's models). The language setting
(`callLanguage`) lists what they hear, which depends on the device more than on its system (December 2026):

| Device | `SpeechTranscriber` | `DictationTranscriber` | Together |
| --- | --- | --- | --- |
| iPhone 18 Pro Max on iOS 27, a Mac with M6 on macOS 27.2 | 45 | 54 | 68 |
| A Mac with Apple silicon on macOS 26.5 (a published list) | 30 | the same 54 | 54 |
| A virtual Mac, which has no `SpeechTranscriber`, on macOS 26 or 27 | – | 20 | 21, with `zh-TW` ([script](listening.md#traditional-chinese)) |

An iPhone 11 or SE (2nd generation) has no `SpeechTranscriber` either; how many languages the other one has there
wasn't measured. A Mac without it uses neither, but [the older recognizer](mac-helper.md#the-older-recognizer).

- A saved setting is matched however it was written (`zh_TW`, `zh-Hant-TW` and `zh-TW` are one language). One no
  recognizer has follows the system's languages, first to last. Shanghainese (`wuu-CN`) is the only one Apple's older
  `SFSpeechRecognizer` had and these lack everywhere.
- **A language only newer devices have** (Dutch, Polish, Thai and 17 more: `SpeechCatalog.onNewerDevices`) isn't heard
  as the next one, which would write nonsense. The iPhone says it can't recognize it and to pick OpenAI or Gemini, and
  the settings keep showing it.
- `SpeechTranscriber(locale:)` ends the process for a locale it doesn't have, so only locales it named itself are asked
  for.
- A list of languages doesn't prove their models install: a Mac with Intel lists 20, and none of the five tried did.
