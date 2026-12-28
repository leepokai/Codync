---
description: Read when asked why Codync hears with SpeechTranscriber, how good on-device speech recognition is, or before changing which recognizer it prefers.
---
# How the recognizers compare

Errors in percent (words in English, characters in Chinese, words and characters when mixed), measured on a Mac
(M6, macOS 27.2) in December 2026; lower is better. *Old* is `SFSpeechRecognizer` through Apple's servers, which the
iPhone's app used where the phone had no model of its own; *dictation* is `DictationTranscriber`.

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
