import type { AnalyticsEvent } from '@shared/analytics'
import type { SpeechEvent, SpeechFailure } from '@shared/speech'
import { speechFailureText, SpeechReport } from './on-device-speech'
import { spokenText, VoiceEngine, VoiceSettings, type VoiceFailureKind } from './voice'

/**
 * The reply's language from its script, for picking a voice (replies may be English while the
 * computer is in Chinese).
 * ponytail: script counting, not NLLanguageRecognizer; misreads Latin-script languages other than the system's.
 */
function languageOf(text: string): string {
  const count = (re: RegExp) => text.match(re)?.length ?? 0
  const latin = count(/[A-Za-z]/g)
  const system = navigator.language
  if (count(/[぀-ヿ]/g) > 0) return 'ja'
  if (count(/[가-힯]/g) > latin / 3) return 'ko'
  if (count(/\p{Script=Han}/gu) > latin / 3) {
    const chinese = navigator.languages.find((l) => l.startsWith('zh'))
    if (chinese) return /Hant|TW|HK|MO/.test(chinese) ? (/HK/.test(chinese) ? 'zh-HK' : 'zh-TW') : 'zh-CN'
    return 'zh-TW'
  }
  return /^(zh|ja|ko)/.test(system) ? 'en' : system.split('-')[0]!
}

/** A system voice in the text's language: the computer's own region first, then local voices. */
function voiceFor(text: string): SpeechSynthesisVoice | null {
  const code = languageOf(text)
  const voices = speechSynthesis.getVoices().filter((v) => v.lang.replace('_', '-').startsWith(code))
  const score = (v: SpeechSynthesisVoice) =>
    (v.lang.replace('_', '-') === navigator.language ? 4 : 0) + (/premium|enhanced/i.test(v.name) ? 2 : 0) + (v.localService ? 1 : 0)
  return voices.sort((a, b) => score(b) - score(a))[0] ?? null
}

/** What each failure counts as in `voice_call_quality`. */
const failureKinds: Record<SpeechFailure, VoiceFailureKind> = {
  microphone_access: 'microphone',
  microphone: 'microphone',
  speech_access: 'microphone',
  offline: 'connection',
  download: 'connection',
  language: 'provider',
  recognition: 'provider',
  dictation_off: 'provider',
  unavailable: 'provider',
}

/**
 * A hands-free voice loop with one bot, all on this computer: speech is transcribed on device (Apple's recognizers in
 * the speech helper, which also ends what's said at a pause), sent as an ordinary message, and the bot's final replies
 * are read aloud with the system voices. The host sees text only.
 */
export class OnDeviceEngine extends VoiceEngine {
  readonly provider = null
  /** The helper is running (between our start and stop). */
  private recognizing = false
  private lastRestart = 0
  private offEvents: (() => void) | null = null
  private speakGeneration = 0

  private send: (text: string) => void
  private report: SpeechReport

  constructor(send: (text: string) => void, track: (event: AnalyticsEvent) => void) {
    super()
    this.send = send
    this.report = new SpeechReport('call', track)
  }

  async start() {
    speechSynthesis.getVoices()
    this.offEvents = window.codync.speech.onEvent((e) => this.event(e))
    this.listen()
  }

  end() {
    if (this.ended) return
    this.ended = true
    this.onActivityChanged?.(false)
    if (this.download) window.codync.speech.cancelDownload()
    this.stopListening()
    this.report.end()
    this.offEvents?.()
    this.offEvents = null
    this.speakGeneration++
    speechSynthesis.cancel()
  }

  protected mutedChanged(on: boolean) {
    if (this.phase !== 'listening') return
    if (on) this.stopListening()
    else this.listen()
  }

  /** Reads a reply aloud (the bot's final message), pausing the microphone meanwhile. */
  speak(markdown: string) {
    const text = spokenText(markdown)
    if (this.ended || !text || this.phase === 'starting' || this.phase === 'failed') return
    this.stopListening()
    this.setPhase('speaking')
    const generation = ++this.speakGeneration
    speechSynthesis.cancel()
    const utterance = new SpeechSynthesisUtterance(text)
    const voice = voiceFor(text)
    if (voice) {
      utterance.voice = voice
      utterance.lang = voice.lang
    }
    // The Mac stores AVSpeechUtterance's rate (0.5 normal); the web's normal is 1.
    const rate = VoiceSettings.rate()
    utterance.rate = rate > 0 ? Math.min(10, Math.max(0.1, rate / 0.5)) : 1
    utterance.onend = () => generation === this.speakGeneration && this.finishedSpeaking()
    utterance.onerror = () => generation === this.speakGeneration && this.finishedSpeaking()
    speechSynthesis.speak(utterance)
  }

  announce(notice: string) {
    this.speak(notice)
  }

  /** Cuts the reply short and goes back to listening. */
  interrupt() {
    if (this.phase !== 'speaking') return
    this.speakGeneration++
    speechSynthesis.cancel()
    this.listen()
  }

  // MARK: listening

  private listen() {
    // A call still getting ready stays so until it hears; muted, it has nothing to get ready.
    if (this.phase === 'speaking' || this.muted) this.setPhase('listening')
    if (this.muted || this.ended) return
    this.recognizing = true
    window.codync.speech.start(VoiceSettings.language() || null, VoiceSettings.pause())
  }

  private stopListening() {
    if (this.recognizing) window.codync.speech.stop()
    this.recognizing = false
    this.download = null
    this.level = 0
  }

  private event(e: SpeechEvent) {
    if (this.ended || !this.recognizing) return
    this.report.event(e)
    switch (e.type) {
      case 'preparing':
        this.download = { language: e.language, share: e.share ?? null }
        return this.changed()
      case 'started':
        this.download = null
        if (this.phase === 'starting') this.setPhase('listening')
        // Muted while it got ready.
        if (this.muted) this.stopListening()
        return
      case 'level':
        if (this.phase === 'listening') this.level = e.value
        return
      case 'heard':
      case 'last_words_missing':
        return
      case 'said':
        // Listening goes on while the bot works: more messages fold into its next turn.
        return this.send(e.text)
      case 'error':
        return this.giveUp(e.kind)
      case 'stopped':
        return this.listenAgain()
    }
  }

  /** Another window took the helper: it's taken back, unless that keeps happening. */
  private listenAgain() {
    this.recognizing = false
    if (Date.now() - this.lastRestart < 1000) {
      // The helper said no reason of its own: analytics hears this one.
      this.report.event({ type: 'error', kind: 'recognition' })
      return this.giveUp('recognition')
    }
    this.lastRestart = Date.now()
    this.listen()
  }

  private finishedSpeaking() {
    if (this.phase !== 'speaking') return
    this.listen()
  }

  private giveUp(failure: SpeechFailure) {
    this.stopListening()
    this.failure = speechFailureText(failure, 'call')
    this.failureKind = failureKinds[failure]
    this.setPhase('failed')
  }
}
