/** Which of Apple's recognizers hears the words (apps/speech-apple `SpeechEngine`). */
export type SpeechEngine = 'speech_transcriber' | 'dictation_transcriber' | 'speech_recognizer'

/** Why on-device speech couldn't start, or gave up: the speech helper's reasons (apps/speech-apple `SpeechFailure`), and `unavailable` when there's no helper to run. */
export type SpeechFailure =
  | 'microphone_access'
  | 'microphone'
  | 'language'
  | 'offline'
  | 'download'
  | 'recognition'
  | 'speech_access'
  | 'dictation_off'
  | 'unavailable'

/** What the speech helper says (native/speech-macos/Sources/Hearing.swift), and what becomes of it. */
export type SpeechEvent =
  /** The language's speech model is on its way onto the Mac, the first time; `share`: how much of it is here (0…1), once that's known. */
  | { type: 'preparing'; engine: SpeechEngine; language: string; share?: number }
  /** What's said is heard from here on. */
  | { type: 'started'; engine: SpeechEngine }
  | { type: 'level'; value: number }
  /** What's being said so far; its last words may still change. */
  | { type: 'heard'; text: string }
  /** All of it, once it's over: after the pause, or the last words after a stop. */
  | { type: 'said'; text: string }
  /** The recognizer never gave the last words of what's being said: it goes on, or is `said`, without them. */
  | { type: 'last_words_missing' }
  | { type: 'error'; kind: SpeechFailure }
  /** Nothing more comes: it was stopped, failed, or went to another window. */
  | { type: 'stopped' }

/** The languages on-device speech hears (BCP 47), and the one of them a saved setting is; null for the system's. */
export interface SpeechLanguages {
  ids: string[]
  picked: string | null
}
