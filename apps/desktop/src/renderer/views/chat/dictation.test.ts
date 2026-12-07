import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { SpeechEvent } from '../../../shared/ipc.ts'
import { normalizeBot } from '../../../shared/models.ts'
import { Dictation, type DictationPlatform } from './dictation.ts'
import { MIN_SAMPLES, PIECE_SAMPLES } from './dictation-pieces.ts'
import { withMentionChip } from './mentions.ts'

/** A stub platform: a speech helper driven by `say`, a microphone fed by `hear`, transcripts on demand. */
function setup(over: Partial<DictationPlatform> = {}) {
  let listener: ((e: SpeechEvent) => void) | null = null
  let feed: ((pcm: Int16Array, level: number) => void) | null = null
  const log: string[] = []
  const pending: { piece: Int16Array; answer: (text: string) => void; fail: (e: Error) => void }[] = []
  const platform: DictationPlatform = {
    speech: {
      start: () => void log.push('speech.start'),
      stop: () => void log.push('speech.stop'),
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
    report: (message) => void log.push(`report ${message}`),
    shortcutTap: () => 'send',
    ...over,
  }
  let box = 'Fix the bug'
  const dictation = new Dictation((change) => (box = change(box)), platform)
  return {
    dictation,
    log,
    pending,
    box: () => box,
    type: (text: string) => void (box += text),
    say: (e: SpeechEvent) => listener?.(e),
    hear: (samples: number) => feed?.(new Int16Array(samples), 0.5),
  }
}

const settle = () => new Promise((done) => setTimeout(done, 0))

test('on-device words go after the draft, and finish waits for the last of them', () => {
  const s = setup()
  s.dictation.start(s.box())
  assert.equal(s.dictation.listening, true)
  s.say({ type: 'partial', text: 'in the' })
  assert.equal(s.box(), 'Fix the bug in the')
  s.say({ type: 'final', text: 'in the parser' })
  let sent = false
  s.dictation.finish(() => (sent = true))
  assert.equal(sent, false)
  s.say({ type: 'final', text: 'today' })
  s.say({ type: 'stopped' })
  assert.equal(s.dictation.listening, false)
  assert.equal(s.box(), 'Fix the bug in the parser today')
  assert.equal(sent, true)
  assert.equal(s.dictation.busy, false)
})

test('a finish without a send keeps the send already waiting for the last on-device words', () => {
  const s = setup()
  s.dictation.start(s.box())
  let sent = false
  s.dictation.finish(() => (sent = true))
  s.dictation.finish()
  s.say({ type: 'final', text: 'today' })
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
    s.say({ type: 'final', text: 'in the parser' })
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
  s.say({ type: 'final', text: 'late' })
  assert.equal(s.box(), 'Fix the bug')
  assert.deepEqual(s.log, ['speech.start', 'speech.stop'])
})

test('a speech error ends it and reports it; a send already asked for goes with the words so far', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say({ type: 'final', text: 'in the parser' })
  let sent = false
  s.dictation.finish(() => (sent = true))
  s.say({ type: 'error', message: 'Speech recognition is off.' })
  assert.equal(s.dictation.error, 'Speech recognition is off.')
  assert.ok(s.log.includes('report Speech recognition is off.'))
  assert.equal(s.dictation.busy, false)
  assert.equal(sent, true)
  assert.equal(s.box(), 'Fix the bug in the parser')
})

test('without on-device speech or a provider, the mic says what to pick', () => {
  const s = setup({ speech: null })
  s.dictation.start(s.box())
  assert.equal(s.dictation.error, 'No speech here. Pick OpenAI or Gemini beside the mic.')
  assert.equal(s.dictation.listening, false)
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

test('with a provider it shows listening only once the microphone is open', async () => {
  let open: (stop: () => void) => void = () => {}
  const s = setup({ provider: () => 'openai', microphone: () => new Promise((done) => (open = done)) })
  s.dictation.start(s.box())
  await settle()
  assert.equal(s.dictation.listening, false)
  assert.equal(s.dictation.startedAt, 0)
  assert.equal(s.dictation.busy, true)
  open(() => {})
  await settle()
  assert.equal(s.dictation.listening, true)
  assert.ok(s.dictation.startedAt > 0)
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
    assert.equal(s.dictation.listening, false, end)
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
  assert.equal(s.dictation.transcribing, true)
  await settle()
  assert.equal(s.pending.length, 2)
  s.pending[1]!.answer('second')
  s.pending[0]!.answer('first')
  await settle()
  assert.equal(s.box(), 'Fix the bug in the parser first second')
  assert.ok(s.log.includes(`count ${(PIECE_SAMPLES * 1.5) / 16000}`))
  assert.equal(sent, true)
  assert.equal(s.dictation.transcribing, false)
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

test('words after a pause go after the words before it (the recognizer starts over without a final)', (t) => {
  t.mock.timers.enable({ apis: ['Date'] })
  const s = setup()
  s.dictation.start(s.box())
  s.say({ type: 'partial', text: 'I fixed' })
  s.say({ type: 'partial', text: 'I fixed the parser' })
  // A pause: on-device recognition (macOS 15+, iOS 18+) restarts its transcript, still not final.
  t.mock.timers.tick(3000)
  s.say({ type: 'partial', text: 'now' })
  s.say({ type: 'partial', text: 'now run the tests' })
  assert.equal(s.box(), 'Fix the bug I fixed the parser now run the tests')
})

test('the end marker closes what was said, so the next words go after it even right away', () => {
  const s = setup()
  s.dictation.start(s.box())
  s.say({ type: 'partial', text: 'I fixed the parser', ends: true })
  s.say({ type: 'partial', text: 'now run all the tests' })
  assert.equal(s.box(), 'Fix the bug I fixed the parser now run all the tests')
})

test('switching a mention chip during on-device dictation keeps the new recipient across speech updates', (t) => {
  t.mock.timers.enable({ apis: ['Date'] })
  const ada = normalizeBot({ id: 'ada', name: 'Ada' })
  const bo = normalizeBot({ id: 'bo', name: 'Bo' })
  const members = [ada, bo]
  const s = setup()
  // Start dictating with an existing @Bo mention, speak partially, then click Ada.
  s.dictation.editBefore(() => '@Bo ')
  s.dictation.start(s.box())
  s.say({ type: 'partial', text: 'in the' })
  assert.equal(s.box(), '@Bo in the')

  s.dictation.editBefore((text) => withMentionChip(text, members, ada))
  assert.equal(s.box(), '@Ada in the')

  s.say({ type: 'final', text: 'in the parser' })
  assert.equal(s.box(), '@Ada in the parser')
  t.mock.timers.tick(3000)
  s.say({ type: 'final', text: 'today' })
  s.dictation.finish()
  s.say({ type: 'stopped' })
  assert.equal(s.box(), '@Ada in the parser today')
})

test('switching a mention chip before speech and switching again mid-dictation keeps the latest recipient', () => {
  const ada = normalizeBot({ id: 'ada', name: 'Ada' })
  const bo = normalizeBot({ id: 'bo', name: 'Bo' })
  const members = [ada, bo]
  const s = setup()
  s.dictation.editBefore(() => '@Bo ')
  s.dictation.start(s.box())
  s.dictation.editBefore((text) => withMentionChip(text, members, ada))
  assert.equal(s.box(), '@Ada ')
  s.say({ type: 'partial', text: 'check' })
  assert.equal(s.box(), '@Ada check')

  s.dictation.editBefore((text) => withMentionChip(text, members, bo))
  assert.equal(s.box(), '@Bo check')
  s.say({ type: 'final', text: 'check the build' })
  assert.equal(s.box(), '@Bo check the build')
})

test('picking a chip on an empty draft mid-dictation prepends the mention without duplicating heard words', () => {
  const ada = normalizeBot({ id: 'ada', name: 'Ada' })
  const bo = normalizeBot({ id: 'bo', name: 'Bo' })
  const members = [ada, bo]
  const s = setup()
  s.dictation.editBefore(() => '')
  s.dictation.start(s.box())
  s.say({ type: 'final', text: 'check the build' })
  s.dictation.editBefore((text) => withMentionChip(text, members, ada))
  assert.equal(s.box(), '@Ada check the build')
  s.say({ type: 'final', text: 'please' })
  assert.equal(s.box(), '@Ada check the build please')
})

test('switching a mention chip during provider dictation keeps the new recipient when transcription lands', async () => {
  const ada = normalizeBot({ id: 'ada', name: 'Ada' })
  const bo = normalizeBot({ id: 'bo', name: 'Bo' })
  const members = [ada, bo]
  const s = setup({ provider: () => 'openai' })
  s.dictation.editBefore(() => '@Bo ')
  s.dictation.start(s.box())
  await settle()
  s.hear(MIN_SAMPLES * 2)
  s.dictation.editBefore((text) => withMentionChip(text, members, ada))
  assert.equal(s.box(), '@Ada ')
  s.dictation.finish()
  await settle()
  s.pending[0]!.answer('check the build')
  await settle()
  assert.equal(s.box(), '@Ada check the build')
})
