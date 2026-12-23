import assert from 'node:assert/strict'
import { existsSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { test } from 'node:test'
import type { AnalyticsEvent } from '@shared/analytics'
import type { SpeechEvent } from '@shared/speech'

// The on-device call driven by a scripted speech helper: what it sends, what it shows while a speech model is on its
// way, and how it gives up.

// The renderer imports without extensions, as the bundler resolves them.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith('.') && context.parentURL && !/\.[a-z]+$/.test(specifier)) {
      const url = new URL(`${specifier}.ts`, context.parentURL)
      if (existsSync(url)) return nextResolve(url.href, context)
    }
    return nextResolve(specifier, context)
  },
})

let listener: ((e: SpeechEvent) => void) | null = null
/** The reply being read aloud. */
let reply: SpeechSynthesisUtterance | null = null
/** What the call asked of the helper. */
let asked: string[] = []
const disk = new Map<string, string>()
Object.assign(globalThis, {
  localStorage: { getItem: (key: string) => disk.get(key) ?? null, setItem: (key: string, value: string) => disk.set(key, value) },
  SpeechSynthesisUtterance: class {},
  speechSynthesis: { getVoices: () => [], cancel() {}, speak: (utterance: SpeechSynthesisUtterance) => void (reply = utterance) },
  window: {
    addEventListener() {},
    codync: {
      speech: {
        available: true,
        start: (locale: string | null, pause: number | null) => void asked.push(`start ${locale} ${pause}`),
        stop: () => void asked.push('stop'),
        cancelDownload: () => void asked.push('cancelDownload'),
        onEvent: (l: (e: SpeechEvent) => void) => {
          listener = l
          return () => void (listener = null)
        },
      },
    },
  },
})
const { OnDeviceEngine } = await import('./OnDeviceEngine.ts')

const started: SpeechEvent = { type: 'started', engine: 'speech_transcriber' }
const preparing: SpeechEvent = { type: 'preparing', engine: 'speech_transcriber', language: 'zh-TW', share: 0.42 }
const done: AnalyticsEvent = { event: 'on_device_speech', use: 'call', engine: 'speech_transcriber', outcome: 'done' }

/** A call that began, before the helper says anything. */
async function call({ muted = false } = {}) {
  asked = []
  const sent: string[] = []
  const events: AnalyticsEvent[] = []
  const engine = new OnDeviceEngine((text) => sent.push(text), (event) => events.push(event))
  engine.muted = muted
  await engine.start()
  return { engine, sent, events, say: (e: SpeechEvent) => listener?.(e) }
}

test('each thing said is sent once it is over, and listening goes on', async () => {
  const { engine, sent, events, say } = await call()
  say(started)
  assert.equal(engine.phase, 'listening')
  say({ type: 'heard', text: 'Run the' })
  assert.deepEqual(sent, [])
  say({ type: 'said', text: 'Run the tests.' })
  say({ type: 'said', text: 'Thanks.' })
  assert.deepEqual(sent, ['Run the tests.', 'Thanks.'])
  assert.deepEqual(asked, ['start null 1.5'], 'the helper never starts over')
  engine.end()
  assert.deepEqual(events, [done])
})

test('a speech model on its way shows until the call hears, and hanging up stops its download', async () => {
  const waited = await call()
  waited.say(preparing)
  assert.equal(waited.engine.phase, 'starting')
  assert.deepEqual(waited.engine.download, { language: 'zh-TW', share: 0.42 })
  waited.say(started)
  assert.equal(waited.engine.phase, 'listening')
  assert.equal(waited.engine.download, null)
  waited.engine.end()
  assert.ok(!asked.includes('cancelDownload'))

  const hungUp = await call()
  hungUp.say(preparing)
  hungUp.engine.end()
  assert.ok(asked.includes('cancelDownload'))
  assert.deepEqual(hungUp.events, [{ event: 'speech_model_download', engine: 'speech_transcriber', outcome: 'cancelled', seconds: 0 }])
})

test('muted while it still gets ready, a call hears nothing until it is unmuted', async () => {
  const { engine, sent, say } = await call()
  engine.muted = true
  say(started)
  assert.equal(engine.phase, 'listening')
  assert.deepEqual(asked, ['start null 1.5', 'stop'])
  say({ type: 'said', text: 'Not for the bot.' })
  assert.deepEqual(sent, [])
  engine.muted = false
  assert.equal(asked.length, 3)
  engine.end()
})

test('unmuted while a reply is read, a call that began muted listens once the reply is over', async () => {
  const { engine, sent, say } = await call({ muted: true })
  engine.speak('The tests pass.')
  engine.muted = false
  assert.equal(engine.phase, 'speaking')
  assert.deepEqual(asked, [])
  reply?.onend?.({} as SpeechSynthesisEvent)
  assert.equal(engine.phase, 'listening')
  assert.deepEqual(asked, ['start null 1.5'])
  say(started)
  say({ type: 'said', text: 'Thanks.' })
  assert.deepEqual(sent, ['Thanks.'])
  engine.end()
})

test('a call says why it gave up, and what to do about it', async () => {
  const reasons = [
    ['microphone_access', 'microphone', 'Allow the microphone for Codync in Settings to talk to your bots.'],
    ['offline', 'connection', 'Speech for this language has to be downloaded once. Connect to the internet, then try again.'],
    ['recognition', 'provider', 'Speech recognition stopped working. Try again, or pick OpenAI or Gemini for voice.'],
  ] as const
  for (const [error, kind, told] of reasons) {
    const { engine, events, say } = await call()
    say({ type: 'error', kind: error })
    assert.equal(engine.phase, 'failed')
    assert.equal(engine.failureKind, kind)
    assert.equal(engine.failure, told)
    engine.end()
    assert.deepEqual(events, [{ event: 'on_device_speech', use: 'call', outcome: 'failed', error }])
  }
})

test('a call takes the helper back from another window, unless that keeps happening', async () => {
  const { engine, events, say } = await call()
  say(started)
  say({ type: 'stopped' })
  assert.deepEqual(asked, ['start null 1.5', 'start null 1.5'])
  assert.equal(engine.phase, 'listening')
  say({ type: 'stopped' })
  assert.equal(engine.phase, 'failed')
  engine.end()
  assert.deepEqual(events, [{ ...done, outcome: 'failed', error: 'recognition' }], 'analytics hears that it gave up')
})
