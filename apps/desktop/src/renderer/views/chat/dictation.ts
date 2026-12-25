import type { AnalyticsEvent, DictationOutcome } from '../../../shared/analytics.ts'
import type { CodyncBridge } from '../../../shared/ipc.ts'
import type { SpeechEvent } from '../../../shared/speech.ts'
import { VoiceKeyRouter, type VoiceKey, type VoiceTap } from '../../../shared/voice-shortcut.ts'
import { Observable } from '../../lib/observable.ts'
import { downloadLabel, speechFailureText, SpeechReport, type SpeechDownload } from '../call/on-device-speech.ts'
import type { VoiceProvider } from '../settings/voice-settings.ts'
import { DictatedText } from './dictated-text.ts'
import { inOrder, joinDictated, MIN_SAMPLES, pieces } from './dictation-pieces.ts'
import { trNow } from '../../lib/tr-now.ts'

/** The running dictation: one recognizer at a time, and a call stops dictation first. */
let active: Dictation | null = null

export function stopDictation() {
  active?.cancel()
}

/** An open microphone usually delivers its first sound well within this; one that takes longer loses words if the bar already runs. */
export const SOUND_LATE_MS = 500

/** What dictation reaches outside itself: `dictation-platform.ts` wires the real ones, tests stub them. */
export interface DictationPlatform {
  /** The on-device speech helper (macOS), or null without one. */
  speech: Pick<CodyncBridge['speech'], 'start' | 'stop' | 'cancelDownload' | 'onEvent'> | null
  /** Why there's no on-device speech here, said when it's picked anyway. */
  noSpeech: string
  /** This window reaches a host, so it can dictate with a provider on the user's key. */
  host: boolean
  /** The on-device recognizer's language; null is the computer's. */
  language(): string | null
  /** The provider picked beside the mic; null is on-device. */
  provider(): VoiceProvider | null
  /** Whether the host holds the provider key. Network failures still reject. */
  checkKey(provider: VoiceProvider): Promise<boolean>
  configureKey(provider: VoiceProvider): void
  /** Opens the microphone as 16 kHz PCM; resolves to what closes it. */
  microphone(out: (pcm: Int16Array, level: number) => void): Promise<() => void>
  /** One piece of a recording, as the provider's text. */
  transcribe(provider: VoiceProvider, piece: Int16Array): Promise<string>
  /** Seconds sent to `provider`, for this month's usage. */
  count(seconds: number, provider: VoiceProvider): void
  track(event: AnalyticsEvent): void
  /** Shows an error, every time (even the same one again). */
  report(message: string): void
  /** What the voice input shortcut's tap after its double tap does (Settings → General). */
  shortcutTap(): VoiceTap
}

/** Recording for a provider: what the microphone heard so far, and how to stop it. */
interface Recording {
  provider: VoiceProvider
  pcm: Int16Array[]
  stopMic: (() => void) | null
  /** When the microphone was open (ms since the epoch); null until then. */
  openedAt: number | null
}

/** What the dictation bar shows: a speech model on its way (nothing is heard yet), the microphone listening, or a recording for a provider waiting for its transcript. */
export type DictationPhase = 'idle' | 'downloading' | 'listening' | 'transcribing'

const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e))

/**
 * Dictation into a message box. With on-device speech (the speech helper; macOS), words reach
 * `edit` as they're recognized, after what was already typed, once the language's speech model is
 * on the Mac; the helper doesn't stop on a pause: it ends on `finish()` once the last words are in,
 * on `cancel()`, on an error, or when another window takes it. With a provider picked beside the
 * mic, it records, and `finish()` has the host transcribe the whole recording with the user's key,
 * then puts it after what's in the box by then. `discard()` drops the recording and what it wrote.
 */
export class Dictation extends Observable {
  phase: DictationPhase = 'idle'
  /** The speech model, while `downloading`. */
  download: SpeechDownload | null = null
  /** When it started listening (ms since the epoch). */
  startedAt = 0
  /** The microphone's level while listening, 0…1. Read it each frame: it doesn't re-render. */
  level = 0
  /** Why the last dictation ended early (no microphone, speech recognition not allowed), until the next. */
  error: string | null = null
  /** The box's text as on-device words leave it, and what of it is the user's own. */
  private text = new DictatedText('')
  /** What hears it, the last phase the bar showed (null: none yet), and what ends it: the bar's stop or a send, once asked. */
  private engine: 'on_device' | VoiceProvider = 'on_device'
  private shown: Exclude<DictationPhase, 'idle'> | null = null
  private ending: DictationOutcome = 'stopped'
  private off: (() => void) | null = null
  /** On-device speech was stopped, and only its last words still come. */
  private isFinishing = false
  /** On-device speech, for analytics. */
  private speechReport: SpeechReport | null = null
  private recording: Recording | null = null
  private done: (() => void) | null = null
  /** Bumped by each start, finish and cancel: a microphone or transcript arriving late for an earlier one is dropped. */
  private generation = 0
  /** Started by the voice input shortcut's double tap: its next tap ends it (and sends, unless set to only stop). */
  private byShortcut = false
  private readonly keys = new VoiceKeyRouter()
  /** Changes the box's text. */
  private readonly edit: (change: (box: string) => string) => void
  private readonly platform: DictationPlatform

  constructor(edit: (change: (box: string) => string) => void, platform: DictationPlatform) {
    super()
    this.edit = edit
    this.platform = platform
  }

  /** On-device speech here, or a host to transcribe with a provider. */
  get available() {
    return this.platform.speech !== null || this.platform.host
  }

  /** The dictation bar's words while `downloading`. */
  get downloadLabel() {
    return this.download && downloadLabel(this.download)
  }

  /** Listening, or stopped and waiting for the last words. */
  get busy() {
    return this.off !== null || this.recording !== null || this.phase === 'transcribing'
  }

  /** Words are still being said or transcribed: a send takes them along, whatever the box holds already. */
  get hasWordsToCome() {
    return this.phase === 'listening' || this.phase === 'transcribing'
  }

  start(draft: string, byShortcut = false) {
    active?.cancel()
    active = this
    this.byShortcut = byShortcut
    this.error = null
    this.text = new DictatedText(draft)
    this.shown = null
    this.ending = 'stopped'
    const { speech } = this.platform
    const provider = this.platform.host ? this.platform.provider() : null
    this.engine = provider ?? 'on_device'
    if (provider) {
      this.recording = { provider, pcm: [], stopMic: null, openedAt: null }
      return void this.record(this.recording, ++this.generation)
    }
    if (!speech) return this.fail(trNow('{error} Pick OpenAI or Gemini beside the mic.').replaceAll('{error}', () => this.platform.noSpeech))
    this.speechReport = new SpeechReport('dictation', (event) => this.platform.track(event))
    this.off = speech.onEvent((e) => this.event(e))
    speech.start(this.platform.language(), null)
  }

  /** Stops listening; `done`, a send, runs once the last words are in the box (recognized, or transcribed for a provider). */
  finish(done?: () => void) {
    this.byShortcut = false
    if (done) this.ending = 'sent'
    if (this.recording) return void this.transcribe(this.recording, done)
    // Still transcribing: `done` waits for it too, so a second Send doesn't go before the words.
    if (this.phase === 'transcribing') {
      if (done) this.done = done
      return
    }
    if (!this.off) return done?.()
    // A finish without `done` (another tab, the bar's stop) keeps a Send already waiting for the last words.
    if (done) this.done = done
    this.isFinishing = true
    this.show('idle')
    this.platform.speech?.stop()
  }

  /**
   * The bar's X: nothing dictated stays. The words already in the box leave it, a transcript still on its way never comes,
   * a send waiting for it is off, and a speech model still downloading stops too; what the user wrote stays.
   */
  discard() {
    if (!this.busy) return
    if (this.phase === 'downloading') this.platform.speech?.cancelDownload()
    const { text } = this
    this.cancel('discarded')
    this.edit((box) => text.discarded(box))
  }

  /** Stops listening now and drops words still on their way: another chat, a call or the box going away, unless `outcome` says more. */
  cancel(outcome: DictationOutcome = 'interrupted') {
    this.byShortcut = false
    this.error = null
    if (!this.busy) return
    this.generation++
    if (this.off) this.platform.speech?.stop()
    this.done = null
    this.ending = outcome
    this.end()
  }

  /**
   * A tap of the voice input shortcut: a tap after its double tap finishes and runs `send`, or only
   * finishes (the words stay in the box) when set to stop. True when it's a double tap that should
   * start: the caller shows its field, then `start(draft, true)`.
   */
  shortcutKey(key: VoiceKey, send: () => void): boolean {
    const action = this.keys.route(key, { byShortcut: this.byShortcut, busy: this.busy })
    if (action === 'end') this.finish(this.platform.shortcutTap() === 'stop' ? undefined : send)
    return action === 'start'
  }

  private event(e: SpeechEvent) {
    this.speechReport?.event(e)
    switch (e.type) {
      case 'preparing':
        if (this.isFinishing) return
        this.download = { language: e.language, share: e.share ?? null }
        return this.show('downloading')
      case 'started':
        if (!this.isFinishing) this.listen()
        return
      case 'level':
        this.level = e.value
        return
      case 'heard':
      case 'said':
        return this.edit((box) => this.text.heard(e.text, box))
      case 'last_words_missing':
        return
      case 'error':
        this.byShortcut = false
        this.ending = 'failed'
        this.error = speechFailureText(e.kind, 'dictation')
        this.platform.report(this.error)
        // The words so far go with a send already asked for.
        return this.end()?.()
      case 'stopped':
        return this.end()?.()
    }
  }

  /**
   * Opens the microphone once the host has the provider's key, so nothing said is lost to a missing
   * one, and listens (the bar shows, its time runs) from the first sound it delivers: an open microphone can take a
   * second or more to, and what was said before would be lost, or the recording be shorter than its timer said.
   */
  private async record(recording: Recording, generation: number) {
    try {
      const hasKey = await this.platform.checkKey(recording.provider)
      if (generation !== this.generation) return
      if (!hasKey) {
        this.end()
        this.platform.configureKey(recording.provider)
        return
      }
      const stop = await this.platform.microphone((pcm, level) => {
        if (recording === this.recording && recording.pcm.length === 0) this.firstSound(recording)
        recording.pcm.push(pcm)
        this.level = level
        if (this.phase !== 'listening' && recording === this.recording) this.listen()
      })
      if (generation !== this.generation) return stop()
      recording.stopMic = stop
      recording.openedAt = Date.now()
    } catch (e) {
      if (generation === this.generation) this.fail(messageOf(e))
    }
  }

  /** Reports a first sound that came late after the microphone opened. */
  private firstSound({ openedAt }: Recording) {
    const delay = openedAt === null ? 0 : Date.now() - openedAt
    if (delay >= SOUND_LATE_MS) this.platform.track({ event: 'dictation_sound_late', delay_ms: delay, pill_shown: this.phase === 'listening' })
  }

  /**
   * Stops recording and puts the provider's transcript of all of it after what's in the box now
   * (typing goes on while it records); `done` runs once it's there.
   */
  private async transcribe(recording: Recording, done?: () => void) {
    const generation = ++this.generation
    recording.stopMic?.()
    this.recording = null
    this.done = done ?? null
    this.level = 0
    const samples = recording.pcm.reduce((n, c) => n + c.length, 0)
    if (samples < MIN_SAMPLES) return void this.end()?.()
    this.show('transcribing')
    try {
      const { provider } = recording
      // Once cancelled, the pieces not sent yet stay unsent (each is billed on the user's key).
      const texts = await inOrder(pieces(recording.pcm), (piece) =>
        generation === this.generation ? this.platform.transcribe(provider, piece) : Promise.reject(new Error('Cancelled')),
      )
      this.platform.count(samples / 16000, provider)
      if (generation !== this.generation) return
      const said = texts.map((t) => t.trim()).filter(Boolean).reduce(joinDictated, '')
      this.edit((box) => joinDictated(box, said))
      this.end()?.()
    } catch (e) {
      if (generation === this.generation) this.fail(messageOf(e))
    }
  }

  /** Shows it listening, timed from now. */
  private listen() {
    this.startedAt = Date.now()
    this.show('listening')
  }

  private show(phase: DictationPhase) {
    this.phase = phase
    if (phase !== 'idle') this.shown = phase
    if (phase !== 'downloading') this.download = null
    if (phase !== 'listening') this.level = 0
    this.changed()
  }

  /** Ends with `message` and nothing to send. */
  private fail(message: string) {
    this.byShortcut = false
    this.ending = 'failed'
    this.error = message
    this.platform.report(message)
    this.done = null
    this.end()
  }

  /** Returns what was waiting for the last words. */
  private end() {
    this.off?.()
    this.off = null
    this.isFinishing = false
    this.speechReport?.end()
    this.speechReport = null
    this.recording?.stopMic?.()
    this.recording = null
    if (this.shown) this.platform.track({ event: 'dictation_ended', outcome: this.ending, during: this.shown, engine: this.engine })
    this.shown = null
    if (active === this) active = null
    const done = this.done
    this.done = null
    this.show('idle')
    return done
  }
}
