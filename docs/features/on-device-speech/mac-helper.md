---
description: Read when changing codync-speech, the Mac's speech helper, or when speech fails on a Mac before macOS 26 or with Intel.
---
# The Mac's speech helper

`apps/desktop/src/main/speech.ts` starts `codync-speech` (`apps/desktop/native/speech-macos/`) for each dictation, and in
a call from one reply to the next; it prints one JSON event a line (`src/shared/speech.ts`). It serves one window at a
time ([dictation](../voice-call.md#dictation)).

- `--locale` is the saved language, `--pause` a call's pause; `--languages <setting>` prints the languages and the one
  that setting is.
- SIGTERM closes the microphone and ends it once the last words are out; SIGINT stops a model's download too. It also
  ends when the app quits, or the page that started it crashes or reloads.
- It runs on macOS 14 and later as one universal binary: what needs macOS 26 is linked weakly.

## The older recognizer

`SFSpeechRecognizer` (`OlderRecognizer.swift`) hears every language on a Mac without `SpeechTranscriber`: before macOS
26, which has no `SpeechAnalyzer`, and with Intel. There `DictationTranscriber` lists 20 languages too, but none of the
five tried would install its model ("asset unavailable after attempted download"), where a virtual Mac with Apple silicon
and the same macOS 26.7.3 took 20 s for each.

Nothing outside the helper can tell which one hears, except by `engine` in the analytics. The older one:

- asks for Speech Recognition, and needs Siri or Dictation on for a language it hears on the Mac;
- has no model to download;
- may say "No" in US English when it's stopped after a few seconds with no sound at all: a dictation shows that, a call
  drops what comes after its stop;
- misses words where a voice starts right with the sound, as when someone speaks at once or goes on after
  [a cut](listening.md), and the end of the last one where it stops with it. So it hears quiet around what's said: half a
  second on each side on the Mac itself, but 2.5 s before it at Apple's servers. Of 40 people who read Chinese from the first
  moment, these lost the first words of 5 without that and of 1 with it; after a cut they lost words 21 times in 88 without,
  and once in 43 with it. Less helps less, and an Intel Mac that has to hear 2.5 s of quiet itself shows the first words a
  second later;
- hears a language on the Mac itself only where macOS has it there, the others at Apple's servers, which behave otherwise
  (`Place`). macOS 15 has US English from the start, and fetched German and Japanese once they were used, but not Chinese
  or Dutch; macOS 14 had none.

| | On the Mac | At Apple's servers |
| --- | --- | --- |
| A result is | What was said since the last pause: after one it starts over with no final result, and `SpeechSegments` keeps the words before | All of it, every time. It may revise a word before the pause |
| Sound in one go | No limit | A minute, and nothing after it: `SpeechListener` ends a stretch before that ([a long one](listening.md)) |
| The network goes | Goes on | Says nothing, without an error. Back within seconds, macOS 14 sends the transcript again from the first word; macOS 15 says nothing more until the next stretch |
| No network at the start | Goes on | "Speech recognition isn't available for this language right now." |

Heard side by side with the helper from before December 2026, on the same recordings, on macOS 14.8 and 15 (Apple silicon)
and 15 (Intel): of 40 people reading Chinese, 17 to 20 % of the characters were wrong or missing, now 9 to 10 %; of 16 each
in English, German, Japanese and Dutch, 9 to 10 % of the letters, now 6 to 8 %. There is punctuation, the last words come
0.1 to 0.4 s after the stop instead of 0.6 s, and a call sends a sentence up to 2 s sooner and no longer cuts it at a short
pause.
