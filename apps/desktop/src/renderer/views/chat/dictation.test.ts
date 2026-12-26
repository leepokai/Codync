import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { AnalyticsEvent } from '../../../shared/analytics.ts'
import type { SpeechEvent } from '../../../shared/speech.ts'
import { Dictation, SOUND_LATE_MS, type DictationPlatform } from './dictation.ts'
import { MIN_SAMPLES, PIECE_SAMPLES } from './dictation-pieces.ts'

/** A stub platform: a speech helper driven by `say`, a microphone fed by `hear`, transcripts on demand. */
function setup(over: Partial<DictationPlatform> = {}) {
  let listener: ((e: SpeechEvent) => void) | null = null
  let feed: ((pcm: Int16Array, level: number) => void) | null = null
  const log: string[] = []
  const events: AnalyticsEvent[] = []
  /** How each dictation the bar showed ended. */
  const ended: string[] = []
  const pending: { piece: Int16Array; answer: (text: string) => void; fail: (e: Error) => void }[] = []
  const platform: DictationPlatform = {
    speech: {
      start: () => void log.push('speech.start'),
      stop: () => void log.push('speech.stop'),
      cancelDownload: () => void log.push('speech.cancelDownload'),
      onEvent: (l) => {
        listener = l
        return () => void (listener = null)
      },
    },
    noSpeech: 'No speech here.',
    host: true,
    language: () => null,
    provider: () => null,
    checkKey: async () => true,
    configureKey: (provider) => void log.push(`configure ${provider}`),
    microphone: async (out) => {
      feed = out
      log.push('mic.open')
      return () => void log.push('mic.close')
    },
    transcribe: (_, piece) => new Promise((answer, fail) => pending.push({ piece, answer, fail })),
    count: (seconds) => void log.push(`count ${seconds}`),
    track: (event) => void (event.event === 'dictation_ended' ? ended.push(`${event.outcome} ${event.during} ${event.engine}`) : events.push(event)),
    report: (message) => void log.push(`report ${message}`),
    shortcutTap: () => 'send',
    ...over,
  }
  let box = 'Fix the bug'
  const dictation = new Dictation((change) => (box = change(box)), platform)
  return {
    dictation,
    log,
    events,
    ended,
    pending,
    box: () => box,
    type: (text: string) => void (box += text),
    say: (e: SpeechEvent) => listener?.(e),
    hear: (samples: number) => feed?.(new Int16Array(samples), 0.5),
  }
}

const settle = () => new Promise((done) => setTimeout(done, 0))
const started: SpeechEvent = { type: 'started', engine: 'speech_transcriber' }

test('on-device words go after the draft, and finish waits for the last of them', () => {
  const s = setup()
  s.dictation.start(s.box())
  assert.equal(s.dictation.phase, 'idle', 'nothing is heard yet')
  s.say(started)
  assert.equal(s.dictation.phase, 'listening')
  s.say({ type: 'heard', text: 'in the' })
  assert.equal(s.box(), 'Fix the bug in the')
  s.say({ type: 'heard', text: 'in the parser. Then' })
  let sent = false
  s.dictation.finish(() => (sent = true))
  assert.equal(s.dictation.phase, 'idle')
  assert.equal(sent, false)
  s.say({ type: 'said', text: 'in the parser. Then run the tests.' })
  s.say({ type: 'stopped' })
  assert.equal(s.box(), 'Fix the bug in the parser. Then run the tests.')
  assert.equal(sent, true)
  assert.equal(s.dictation.busy, false)
  assert.deepEqual(s.events, [{ event: 'on_device_speech', use: 'dictation', engine: 'speech_transcriber', outcome: 'done' }])
})

test('a speech model on its way shows how much of it is here, and listening waits for it', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say({ type: 'preparing', engine: 'speech_transcriber', language: 'zh-TW' })
  assert.equal(s.dictation.phase, 'downloading')
  assert.deepEqual(s.dictation.download, { language: 'zh-TW', share: null })
  s.say({ type: 'preparing', engine: 'speech_transcriber', language: 'zh-TW', share: 0.42 })
  assert.deepEqual(s.dictation.download, { language: 'zh-TW', share: 0.42 })
  assert.equal(s.dictation.downloadLabel, 'Getting ready… 42%')
  assert.equal(s.dictation.startedAt, 0)
  s.say(started)
  assert.equal(s.dictation.phase, 'listening')
  assert.equal(s.dictation.download, null)
  assert.equal(s.dictation.downloadLabel, null)
  assert.ok(s.dictation.startedAt > 0)
})

test("the X stops the speech model's download, and that is no error", () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say({ type: 'preparing', engine: 'speech_transcriber', language: 'zh-TW' })
  s.dictation.discard()
  assert.equal(s.log[1], 'speech.cancelDownload')
  assert.equal(s.dictation.busy, false)
  assert.equal(s.dictation.error, null)
  assert.deepEqual(s.events, [{ event: 'speech_model_download', engine: 'speech_transcriber', outcome: 'cancelled', seconds: 0 }])
})

test('a send while it gets ready goes at once, and what was on its way brings no bar back', () => {
  for (const late of [started, { type: 'preparing', engine: 'speech_transcriber', language: 'zh-TW', share: 0.5 } as const]) {
    const s = setup()
    s.dictation.start(s.box())
    s.say({ type: 'preparing', engine: 'speech_transcriber', language: 'zh-TW' })
    let sent = false
    s.dictation.finish(() => (sent = true))
    s.say(late)
    assert.equal(s.dictation.phase, 'idle', late.type)
    s.say({ type: 'stopped' })
    assert.equal(sent, true, late.type)
    assert.equal(s.box(), 'Fix the bug')
    assert.ok(!s.log.includes('speech.cancelDownload'), 'the next dictation needs the same model')
  }
})

test('a finish without a send keeps the send already waiting for the last on-device words', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say(started)
  let sent = false
  s.dictation.finish(() => (sent = true))
  s.dictation.finish()
  s.say({ type: 'said', text: 'today' })
  s.say({ type: 'stopped' })
  assert.equal(sent, true)
  assert.equal(s.box(), 'Fix the bug today')
})

test("the voice input shortcut's tap sends, or set to stop, only stops and keeps the words in the box (#385)", () => {
  for (const tap of ['send', 'stop'] as const) {
    const s = setup({ shortcutTap: () => tap })
    let sent = false
    const send = () => void (sent = true)
    assert.equal(s.dictation.shortcutKey('double', send), true)
    s.dictation.start(s.box(), true)
    s.say(started)
    s.say({ type: 'heard', text: 'in the parser' })
    assert.equal(s.dictation.shortcutKey('tap', send), false)
    s.say({ type: 'stopped' })
    assert.equal(s.dictation.busy, false)
    assert.equal(s.box(), 'Fix the bug in the parser')
    assert.equal(sent, tap === 'send', tap)
  }
})

test('cancel drops words still on their way', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.dictation.cancel()
  s.say({ type: 'said', text: 'late' })
  assert.equal(s.box(), 'Fix the bug')
  assert.deepEqual(s.log, ['speech.start', 'speech.stop'])
})

test('a speech error ends it and says what helps; a send already asked for goes with the words so far', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say(started)
  s.say({ type: 'heard', text: 'in the parser' })
  let sent = false
  s.dictation.finish(() => (sent = true))
  s.say({ type: 'error', kind: 'recognition' })
  const told = 'Speech recognition stopped working. Try again, or pick OpenAI or Gemini for voice.'
  assert.equal(s.dictation.error, told)
  assert.ok(s.log.includes(`report ${told}`))
  assert.equal(s.dictation.busy, false)
  assert.equal(sent, true)
  assert.equal(s.box(), 'Fix the bug in the parser')
  assert.deepEqual(s.events, [
    { event: 'on_device_speech', use: 'dictation', engine: 'speech_transcriber', outcome: 'failed', error: 'recognition' },
  ])
})

test('without the internet, dictating in a new language says to connect', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say({ type: 'error', kind: 'offline' })
  assert.equal(s.dictation.error, 'Speech for this language has to be downloaded once. Connect to the internet, then try again.')
  assert.equal(s.dictation.phase, 'idle')
  assert.deepEqual(s.events, [{ event: 'on_device_speech', use: 'dictation', outcome: 'failed', error: 'offline' }])
})

test('without on-device speech or a provider, the mic says what to pick', () => {
  const s = setup({ speech: null })
  s.dictation.start(s.box())
  assert.equal(s.dictation.error, 'No speech here. Pick OpenAI or Gemini beside the mic.')
  assert.equal(s.dictation.phase, 'idle')
})

test('a provider without a key opens settings without an error or microphone', async () => {
  const s = setup({ provider: () => 'openai', checkKey: async () => false })
  s.dictation.start(s.box())
  await settle()
  assert.equal(s.dictation.error, null)
  assert.deepEqual(s.log, ['configure openai'])
  assert.ok(!s.log.includes('mic.open'))
  assert.equal(s.dictation.busy, false)
})

test('with a provider it shows listening only once the open microphone delivers sound', async () => {
  let open: (stop: () => void) => void = () => {}
  let hear: (pcm: Int16Array, level: number) => void = () => {}
  const s = setup({ provider: () => 'openai', microphone: (out) => new Promise((done) => { open = done; hear = out }) })
  s.dictation.start(s.box())
  await settle()
  assert.equal(s.dictation.phase, 'idle')
  assert.equal(s.dictation.startedAt, 0)
  assert.equal(s.dictation.busy, true)
  open(() => {})
  await settle()
  assert.equal(s.dictation.phase, 'idle', 'open, and silent so far')
  hear(new Int16Array(2048), 0.5)
  assert.equal(s.dictation.phase, 'listening')
  assert.ok(s.dictation.startedAt > 0)
  s.dictation.cancel()
  hear(new Int16Array(2048), 0.5)
  assert.equal(s.dictation.phase, 'idle', 'a late sound starts nothing')
})

test('a first sound that comes late is reported once, with whether the pill already ran', async (t) => {
  t.mock.timers.enable({ apis: ['Date'] })
  const late = async (wait: number) => {
    const s = setup({ provider: () => 'openai' })
    s.dictation.start(s.box())
    await settle()
    t.mock.timers.tick(wait)
    s.hear(2048)
    t.mock.timers.tick(wait)
    s.hear(2048)
    s.dictation.cancel()
    return s.events
  }
  assert.deepEqual(await late(SOUND_LATE_MS), [{ event: 'dictation_sound_late', delay_ms: SOUND_LATE_MS, pill_shown: false }])
  assert.deepEqual(await late(SOUND_LATE_MS - 1), [])
})

test('stopped or cancelled while the microphone opens, it lets the microphone go and never listens', async () => {
  for (const end of ['finish', 'cancel'] as const) {
    let open: (stop: () => void) => void = () => {}
    let closed = false
    const s = setup({ provider: () => 'openai', microphone: () => new Promise((done) => (open = done)) })
    s.dictation.start(s.box())
    await settle()
    s.dictation[end]()
    open(() => (closed = true))
    await settle()
    assert.equal(closed, true, end)
    assert.equal(s.dictation.phase, 'idle', end)
    assert.equal(s.dictation.busy, false, end)
    assert.equal(s.pending.length, 0, end)
  }
})

test("a provider's transcript lands after what's in the box by then, in order, then done runs", async () => {
  const s = setup({ provider: () => 'gemini' })
  s.dictation.start(s.box())
  await settle()
  s.hear(PIECE_SAMPLES)
  s.hear(PIECE_SAMPLES / 2)
  s.type(' in the parser')
  let sent = false
  s.dictation.finish(() => (sent = true))
  assert.ok(s.log.includes('mic.close'))
  assert.equal(s.dictation.phase, 'transcribing')
  await settle()
  assert.equal(s.pending.length, 2)
  s.pending[1]!.answer('second')
  s.pending[0]!.answer('first')
  await settle()
  assert.equal(s.box(), 'Fix the bug in the parser first second')
  assert.ok(s.log.includes(`count ${(PIECE_SAMPLES * 1.5) / 16000}`))
  assert.equal(sent, true)
  assert.equal(s.dictation.phase, 'idle')
})

test('Send again while transcribing still waits for the transcript', async () => {
  const s = setup({ provider: () => 'openai' })
  s.dictation.start(s.box())
  await settle()
  s.hear(MIN_SAMPLES * 2)
  const sent: string[] = []
  s.dictation.finish(() => sent.push(s.box()))
  s.dictation.finish(() => sent.push(s.box()))
  await settle()
  assert.deepEqual(sent, [])
  s.pending[0]!.answer('and the follow-up')
  await settle()
  assert.deepEqual(sent, ['Fix the bug and the follow-up'])
})

test('cancel while transcribing drops the transcript and the send waiting for it', async () => {
  const s = setup({ provider: () => 'openai' })
  s.dictation.start(s.box())
  await settle()
  s.hear(MIN_SAMPLES * 2)
  let sent = false
  s.dictation.finish(() => (sent = true))
  await settle()
  s.dictation.cancel()
  s.pending[0]!.answer('too late')
  await settle()
  assert.equal(s.box(), 'Fix the bug')
  assert.equal(sent, false)
  assert.equal(s.dictation.busy, false)
})

test('a recording under half a second is dropped without a request', async () => {
  const s = setup({ provider: () => 'openai' })
  s.dictation.start(s.box())
  await settle()
  s.hear(MIN_SAMPLES - 1)
  let sent = false
  s.dictation.finish(() => (sent = true))
  await settle()
  assert.equal(s.pending.length, 0)
  assert.equal(sent, true)
  assert.equal(s.box(), 'Fix the bug')
})

test('a failed transcription reports it and sends nothing', async () => {
  const s = setup({ provider: () => 'openai' })
  s.dictation.start(s.box())
  await settle()
  s.hear(MIN_SAMPLES * 2)
  let sent = false
  s.dictation.finish(() => (sent = true))
  await settle()
  s.pending[0]!.fail(new Error('Host error 500'))
  await settle()
  assert.equal(s.dictation.error, 'Host error 500')
  assert.equal(sent, false)
  assert.equal(s.dictation.busy, false)
})

test("the bar's X takes on-device words back out, and what the user typed stays, before and since", () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say(started)
  s.say({ type: 'heard', text: 'in the' })
  s.type(' please')
  s.say({ type: 'heard', text: 'in the parser' })
  assert.equal(s.box(), 'Fix the bug in the parser please')
  s.dictation.discard()
  assert.equal(s.dictation.busy, false)
  assert.equal(s.box(), 'Fix the bug please')
  s.say({ type: 'said', text: 'too late' })
  assert.equal(s.box(), 'Fix the bug please')
  assert.deepEqual(s.ended, ['discarded listening on_device'])
})

for (const whileTranscribing of [true, false]) {
  test(`a recording discarded while ${whileTranscribing ? 'transcribing' : 'listening'} never reaches the box, nor is it sent`, async () => {
    const s = setup({ provider: () => 'openai' })
    s.dictation.start(s.box())
    await settle()
    s.hear(MIN_SAMPLES)
    s.type(' today')
    let sent = false
    if (whileTranscribing) s.dictation.finish(() => (sent = true))
    s.dictation.discard()
    assert.equal(s.dictation.phase, 'idle')
    for (const { answer } of s.pending) answer('too late')
    await settle()
    assert.equal(s.pending.length, whileTranscribing ? 1 : 0)
    assert.equal(s.box(), 'Fix the bug today')
    assert.equal(sent, false)
    assert.ok(s.log.includes('mic.close'))
    assert.deepEqual(s.ended, [`discarded ${whileTranscribing ? 'transcribing' : 'listening'} openai`])
  })
}

test('each dictation says once how it ended, a send asked for while a stop waits included', async () => {
  const s = setup({ provider: () => 'gemini' })
  const record = async (samples: number) => {
    s.dictation.start(s.box())
    await settle()
    s.hear(samples)
  }
  await record(MIN_SAMPLES)
  s.dictation.finish()
  s.dictation.finish(() => {})
  s.pending[0]!.answer('words')
  await settle()
  await record(MIN_SAMPLES)
  s.dictation.finish()
  s.pending[1]!.fail(new Error('Offline'))
  await settle()
  await record(2)
  s.dictation.finish()
  await record(2)
  s.dictation.cancel()
  s.dictation.cancel()
  assert.deepEqual(s.ended, ['sent transcribing gemini', 'failed transcribing gemini', 'stopped listening gemini', 'interrupted listening gemini'])
})
