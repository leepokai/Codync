import type { AnalyticsEvent, SpeechUse } from '../../../shared/analytics.ts'
import { fill } from '../../../shared/fill.ts'
import type { SpeechEngine, SpeechEvent, SpeechFailure } from '../../../shared/speech.ts'
import { languageName, trNow } from '../../lib/tr-now.ts'

// What dictation and an on-device call share (kit `OnDeviceSpeech`): the words for a speech model on its way and for a
// failure, and what analytics hears.

/** A language's speech model on its way onto the Mac; until it's here nothing can be heard. */
export interface SpeechDownload {
  /** The language's id. */
  language: string
  /** How much of it is here, 0…1; null until that's known. */
  share: number | null
}

const counted = (text: string, { share }: SpeechDownload) => (share === null ? text : `${text} ${Math.floor(share * 100)}%`)

/** A call's line: "Getting English (United States) speech ready… 42%". */
export const downloadLine = (download: SpeechDownload) =>
  counted(fill(trNow('Getting {language} speech ready…'), { language: languageName(download.language) }), download)

/** The recording pill's, which has little room: "Getting ready… 42%". */
export const downloadLabel = (download: SpeechDownload) => counted(trNow('Getting ready…'), download)

/** What the user is told, and what helps. */
export function speechFailureText(failure: SpeechFailure, use: SpeechUse): string {
  switch (failure) {
    case 'microphone_access':
      return use === 'call' ? trNow('Allow the microphone for Codync in Settings to talk to your bots.') : trNow('Allow microphone access in Settings to dictate.')
    case 'microphone':
      return trNow("The microphone isn't available.")
    case 'language':
      return trNow("Speech recognition isn't available for this language right now.")
    case 'offline':
      return trNow('Speech for this language has to be downloaded once. Connect to the internet, then try again.')
    case 'download':
      return trNow("Couldn't download speech for this language. Try again in a few minutes.")
    case 'recognition':
      return trNow('Speech recognition stopped working. Try again, or pick OpenAI or Gemini for voice.')
    case 'speech_access':
      return trNow('Allow Speech Recognition for Codync in Settings to talk to your bots.')
    case 'dictation_off':
      return trNow('Siri and Dictation are off on this Mac. Turn on Dictation in System Settings → Keyboard, or pick OpenAI or Gemini for voice.')
    case 'unavailable':
      return trNow("On-device speech isn't available in this build.")
  }
}

/** One dictation's or call's on-device speech for analytics (never content): the model's download, and how it all ended. */
export class SpeechReport {
  private engine: SpeechEngine | undefined
  private downloadingSince: number | null = null
  private started = false
  private lastWordsMissing = false
  private failure: SpeechFailure | null = null

  private readonly use: SpeechUse
  private readonly track: (event: AnalyticsEvent) => void
  private readonly now: () => number

  constructor(use: SpeechUse, track: (event: AnalyticsEvent) => void, now: () => number = Date.now) {
    this.use = use
    this.track = track
    this.now = now
  }

  /** Each of the helper's events. */
  event(e: SpeechEvent) {
    if (e.type === 'preparing' || e.type === 'started') this.engine = e.engine
    if (e.type === 'preparing') this.downloadingSince ??= this.now()
    if (e.type === 'started') {
      this.started = true
      this.downloaded({ outcome: 'installed' })
    }
    if (e.type === 'last_words_missing') this.lastWordsMissing = true
    if (e.type === 'error') {
      this.failure = e.kind
      this.downloaded({ outcome: 'failed', error: e.kind })
    }
  }

  /** Nothing more is heard. Speech given up before it was heard counts as its download only. */
  end() {
    this.downloaded({ outcome: 'cancelled' })
    const known = { ...(this.engine && { engine: this.engine }), ...(this.lastWordsMissing && { last_words_missing: true as const }) }
    if (this.failure) this.track({ event: 'on_device_speech', use: this.use, ...known, outcome: 'failed', error: this.failure })
    else if (this.started) this.track({ event: 'on_device_speech', use: this.use, ...known, outcome: 'done' })
  }

  private downloaded(end: { outcome: 'installed' | 'cancelled' } | { outcome: 'failed'; error: SpeechFailure }) {
    if (this.downloadingSince === null || !this.engine) return
    const seconds = Math.round((this.now() - this.downloadingSince) / 1000)
    this.downloadingSince = null
    this.track({ event: 'speech_model_download', engine: this.engine, ...end, seconds })
  }
}
