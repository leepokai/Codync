---
description: Read when on-device dictation or a call on the iPhone or the Mac drops, repeats or delays words, sends too soon, or writes the wrong Chinese characters.
---
# From sound to words

The client owns the microphone and hands over 16 kHz mono PCM16 with its level (`MicTap`), so a recording does as well.
An audio interface with two inputs is heard on both, one with more on its first. A microphone in only one of two comes
at half its loudness, which the recognizers hear as well. `SpeechListener` (`apps/speech-apple`) says `started` with
the first sound, then `heard` (the words so far, whose last ones may still change), `said` (all of them) and `failed`.

- **Drafts and final words.** A recognizer reports drafts, which the next report replaces, then final words, which stay
  (`Transcript`). `SpeechTranscriber` reports about once a second, so words appear in steps of about a second, the first
  ones 1 to 2 s after speaking starts. `DictationTranscriber` reports sooner.
- **A call's pause** (1, 1.5 or 2.5 s) ends what's being said, and the next words start a new message. The recognizers
  can't tell when someone stops: `SpeechDetector` gave nothing, and a report a second is too coarse. So
  `PauseDetector` goes by the microphone's level against the quiet around it, and where the voice doesn't stand out
  (constant noise), by no new words for the pause plus a second. No sound is lost between two messages.
- **The end** (the pill's stop, a send) closes the microphone and waits for the last words: 26 to 135 ms.
- **Last words that don't come** (the network goes while Apple's servers hear) are given up once the recognizer has said
  nothing for 3 s after the sound's end, and what was heard is said: at the end, and after each pause of a call. It's
  logged, and counted as `last_words_missing` on [`on_device_speech`](../../reference/analytics-events.md).
- **A long one.** Apple's servers hear a minute in one go ([the older recognizer](mac-helper.md#the-older-recognizer)), so
  what's said for longer goes to them in stretches of 50 to 56 s, cut at the first quiet moment. It stays one text, with
  a space at the cut, but none in Chinese or Japanese (`continued(with:)`).
- **A recognition that stops by itself** starts again and keeps its words. Three in a row that stop within 2 s end it
  (`recognition`).
- **Another microphone** (AirPods) or an interruption: the engine starts again on the new one with the words kept.
  A call pauses for an interruption ([phases and recovery](../voice-call.md#phases-and-recovery)); dictation ends as
  with its stop.

## Traditional Chinese

`SpeechTranscriber` writes it by swapping its Simplified characters one by one, which gets those with two forms wrong
(隻是, 字典裏). Codync asks for the Simplified twin (`zh-CN` for `zh-TW`, `yue-CN` for `zh-HK`), which hears the same
words, and converts them (`SpeechScript`): the system's conversion, which goes by phrase, plus rules for what it still
gets wrong. On 25,000 sentences about 5 characters in 10,000 stay wrong, against 16 with the system's conversion alone.
A device whose `DictationTranscriber` has no `zh-TW` gets it the same way: Apple's own match for it there is sometimes
`zh-HK`, which is Cantonese.
