import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { AnalyticsEvent } from '../../../shared/analytics.ts'
import type { SpeechEvent } from '../../../shared/speech.ts'
import { downloadLabel, downloadLine, SpeechReport } from './on-device-speech.ts'

const started: SpeechEvent = { type: 'started', engine: 'dictation_transcriber' }
const preparing: SpeechEvent = { type: 'preparing', engine: 'dictation_transcriber', language: 'el-GR' }

/** What analytics hears of `events` (a number: that many seconds pass), then the end. */
function reported(...events: (SpeechEvent | number)[]) {
  const tracked: AnalyticsEvent[] = []
  let now = 0
  const report = new SpeechReport('call', (event) => tracked.push(event), () => now)
  for (const event of events) {
    if (typeof event === 'number') now += event * 1000
    else report.event(event)
  }
  report.end()
  return tracked
}

test("a speech model's download is reported once, with how it ended and how long it took", () => {
  const download = { event: 'speech_model_download', engine: 'dictation_transcriber' } as const
  const speech = { event: 'on_device_speech', use: 'call', engine: 'dictation_transcriber' } as const
  assert.deepEqual(reported(preparing, 4, { ...preparing, share: 0.5 }, 5, started, 60), [
    { ...download, outcome: 'installed', seconds: 9 },
    { ...speech, outcome: 'done' },
  ])
  assert.deepEqual(reported(preparing, 3), [{ ...download, outcome: 'cancelled', seconds: 3 }], 'given up before anything was heard')
  assert.deepEqual(reported(preparing, 2, { type: 'error', kind: 'download' }), [
    { ...download, outcome: 'failed', error: 'download', seconds: 2 },
    { ...speech, outcome: 'failed', error: 'download' },
  ])
})

test('speech that began reports its end, and one that never did reports nothing', () => {
  assert.deepEqual(reported(started, { type: 'said', text: 'Run the tests.' }, started), [
    { event: 'on_device_speech', use: 'call', engine: 'dictation_transcriber', outcome: 'done' },
  ])
  assert.deepEqual(reported(), [])
})

test('last words that never came are reported once, however it ended', () => {
  const missing = { type: 'last_words_missing' } as const
  const speech = { event: 'on_device_speech', use: 'call', engine: 'dictation_transcriber', last_words_missing: true } as const
  assert.deepEqual(reported(started, missing, { type: 'said', text: 'Run the' }, missing), [{ ...speech, outcome: 'done' }])
  assert.deepEqual(reported(started, missing, { type: 'error', kind: 'recognition' }), [{ ...speech, outcome: 'failed', error: 'recognition' }])
})

test("a download's line names the language, and its share once that's known", () => {
  assert.equal(downloadLine({ language: 'el-GR', share: null }), 'Getting Greek (Greece) speech ready…')
  assert.equal(downloadLine({ language: 'el-GR', share: 0.429 }), 'Getting Greek (Greece) speech ready… 42%')
  assert.equal(downloadLabel({ language: 'el-GR', share: 0.429 }), 'Getting ready… 42%')
})
